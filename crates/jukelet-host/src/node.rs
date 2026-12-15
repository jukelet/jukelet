//! A node: the core, the linked plugins of a configuration, and the loop between them (ADR 0003, ADR 0004).
//!
//! The node turns what plugins report into inputs of the core and executes the effects the core returns:
//! it renders tiles and sends them to surfaces, and it hands play requests to outputs. [`Node::pump`] does
//! that until nothing is left to do.
//!
//! The node runs on one thread and is synchronous: it waits for each plugin call before the next thing happens, and
//! tests decide when time passes. A plugin that panics is contained at the boundary of its calls (the module
//! `contain`, F-PLG-4). A program may make each instance on a thread of its own ([`Apart`], ADR 0042): the node then
//! waits for a call of it no longer than its deadline, and an instance that does not answer in time fails as one that
//! panicked does. One made in place, as a host without threads makes it, holds the node until a call that hangs
//! returns.

mod apart;
mod api;
mod browse;
mod devices;

pub(crate) use api::utc;
mod contain;
mod edits;
mod integrations;
mod keeping;
mod marks;
mod operate;
mod sign_ins;
mod trace;
mod users;
pub use apart::{Apart, DEADLINE, Hand};
pub use api::Media;
use contain::Contained;
pub use contain::Fuse;

/// What a sound is for (F-ACT-11): the announcement it becomes once it is made, with the text it says, or none, as it
/// is made ahead of time for the configuration of this number.
enum Sound {
    Said(Said, String),
    Ahead(u64),
}

/// The announcement a sound becomes once it is made.
struct Said {
    output: ConfigKey,
    kind: String,
    priority: u8,
    within_ms: u64,
    surface: Option<SurfaceId>,
    /// When it was asked for.
    asked: web_time::Instant,
    /// Its number among the sounds asked for.
    number: u64,
}

#[cfg(test)]
mod tests;

use crate::audit;
use crate::cache::{Cache, Entry as Listed};
use crate::caller::Caller;
use crate::clock::{Clock, Zone};
use crate::connectivity::{Host, Probe};
use crate::http;
use crate::identity::Identity;
use crate::messages::Messages;
use crate::pictures::{self as named, Origin as Had, Pictures};
use crate::speech::{Job, Made, Speech};
use jukelet_api::audit::Audited;
use jukelet_api::playback::Now;
use jukelet_api::station::Blocking;
use jukelet_api::stream;
use jukelet_api::surface::Shown;
use jukelet_core::announce::Unspoken;
use jukelet_core::config::{self, Config, ItemAtSource, PluginInstance, Shift, Station};
use jukelet_core::letters;
use jukelet_core::message::{Language, Message};
use jukelet_core::series::{ListedEntry, ListedSeason};
use jukelet_core::storage::{MemoryStore, Record, Store, StoreError};
use jukelet_core::time::Confidence;
use jukelet_core::{
    Core, Effect, Event, Input, Output as CoreOutput, PinOutcome, PlayId, Refusal, RequestOutcome,
    Setup, SourceSignIns, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, NodeId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{
    Accepts, Encoding, Form, Plan, Scheme, Transformer, address_needs_internet,
};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{Icon, ImageRef, Tile};
use jukelet_domain::tree::{Node as TreeNode, NodeAt};
use jukelet_plugin_api::host_api::HostApi;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_api::output::{
    AcceptedForms, Clip, Foreign as ForeignReported, NowPlaying, Output, Overlay, PlayRequest,
    Position, Transport as Reported,
};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Image, KeyGrid, Surface};
use jukelet_plugin_api::tree_provider::Node as PluginNode;
use jukelet_plugin_api::types::{
    Artwork as PluginArtwork, Encoding as PluginEncoding, Error as PluginError, HttpStream,
    ItemKind, ItemPage, LocalFile, Page, PlayableForm, ServiceUri,
};
use jukelet_render::{FontSet, Picture, Profile, Theme, render};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime};

/// The side of the largest key a surface may have, in pixels; a surface with larger keys is not drawn. The plugin
/// contract does not bound it; this is the renderer's bound, from which the size of kept pictures follows too.
pub const LARGEST_KEY: u16 = jukelet_render::LARGEST_TILE;

/// The function that turns a tile into pixels.
type Renderer = fn(
    &Tile,
    Option<&Picture>,
    &Profile,
    &Theme,
    &FontSet,
) -> Result<jukelet_render::Image, jukelet_render::RenderError>;

/// The settings of a plugin instance, as the configuration document has them.
pub type Settings = serde_json::Map<String, serde_json::Value>;

/// The linked plugins a program was built with. The node asks for an instance of each plugin its
/// configuration names; an `Err` says why there is none, in words for the person who wrote the configuration.
pub trait Plugins {
    /// The JSON Schema of the settings of each plugin the program has, which the node puts into its answer to
    /// `config.schema` ([`crate::config::schema::typed`]). A program whose plugins declare none has none, as this
    /// default says.
    fn declared_settings(&self) -> Vec<crate::config::schema::Declared> {
        Vec::new()
    }
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String>;
    /// The source of the instance `key` of the configuration. A plugin whose service has accounts is told here
    /// which the household names and under which key the instance keeps their sign-ins; any other is made by
    /// [`source`](Self::source), as this does. A plugin that asks a service through the node's HTTPS client is given
    /// the client's hand through `requests`, so that the node can say how many requests the source made (D172 of
    /// `plan-0.4.md`); a program that hands a plugin another way to its service counts in it itself.
    fn source_of(
        &self,
        key: &ConfigKey,
        instance: &config::SourceInstance,
        requests: &crate::http::Requests,
    ) -> Result<Box<dyn Source>, String> {
        let _ = (key, requests);
        self.source(&instance.plugin, &instance.settings)
    }
    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String>;
    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String>;
    /// The source the node makes, as [`source_of`](Self::source_of) makes it, with its `fuse` as for
    /// [`fused_output`](Self::fused_output).
    fn fused_source(
        &self,
        key: &ConfigKey,
        instance: &config::SourceInstance,
        requests: &crate::http::Requests,
        fuse: &Fuse,
    ) -> Result<Box<dyn Source>, String> {
        let _ = fuse;
        self.source_of(key, instance, requests)
    }
    /// The output the node makes, as [`output`](Self::output) makes it. A program that also calls the instance
    /// itself, outside the node, as it polls the devices of its plugins, makes those calls through `fuse`
    /// ([`Fuse::call`]), so that a panic in them is contained as one in the node's calls is (F-PLG-4). A program that
    /// makes the instance on a thread of its own hands `fuse` to [`Apart::make`] instead, and calls the instance
    /// through the [`Hand`] that [`Apart::hand`] gives it (ADR 0042).
    fn fused_output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Output>, String> {
        let _ = fuse;
        self.output(plugin, settings, host)
    }
    /// An instance of the integration plugin `plugin` (contract 0.17), which asks the node through `host`; its settings
    /// have the secrets they name filled in. A program without integration plugins has none, as this default says.
    fn integration(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostApi>,
    ) -> Result<Box<dyn Integration>, String> {
        let _ = (settings, host);
        Err(format!("this program has no integration plugin '{plugin}'"))
    }
    /// The integration the node makes, as [`integration`](Self::integration) makes it, with its `fuse` as for
    /// [`fused_output`](Self::fused_output).
    fn fused_integration(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostApi>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Integration>, String> {
        let _ = fuse;
        self.integration(plugin, settings, host)
    }
    /// The surface the node makes, as [`surface`](Self::surface) makes it, with its `fuse` as for
    /// [`fused_output`](Self::fused_output).
    fn fused_surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Surface>, String> {
        let _ = fuse;
        self.surface(plugin, settings, host)
    }
    /// The output and surface plugins of the program, with how the devices of each are found while the
    /// configuration has no instance of it (`node.devices`). A program that says none has the node answer only the
    /// devices of the configuration's instances, as this default does.
    fn findable(&self) -> Vec<Findable> {
        Vec::new()
    }
}

/// An output or a surface plugin of the program, as `node.devices` lists it.
#[derive(Clone)]
pub struct Findable {
    pub kind: jukelet_api::node::DeviceKind,
    pub plugin: Slug,
    pub finding: Finding,
}

/// How the devices of a plugin are found while the configuration has no instance of it.
#[derive(Clone)]
pub enum Finding {
    /// By a search, which the node runs on a thread of its own, at most one at a time for the plugin. A search opens
    /// no device and sends a device no command, so that it neither disturbs what plays nor takes a device another
    /// program holds, and it ends within some seconds; an `Err` says why it failed, in words for a person.
    Search(DeviceSearch),
    /// Not without an instance, for the reason given: its devices come from its settings or from an account.
    Not(String),
}

/// A search for the devices of a plugin, as [`Finding::Search`] runs it.
pub type DeviceSearch = Arc<dyn Fn() -> Result<Vec<FoundDevice>, String> + Send + Sync>;

/// A device a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundDevice {
    /// Its identifier, as an instance of the plugin would name it.
    pub id: String,
    /// What it is called, as an instance of the plugin would name it.
    pub name: String,
    /// What the device is, as its maker or the system names it, where the search learnt it.
    pub model: Option<String>,
}

/// A sign-in the program keeps something of (F-CFG-10), as the node is told of it: the keys it was kept under, and
/// nothing of what is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptSignIn {
    /// The key the source had in the configuration when the sign-in was kept.
    pub source: String,
    /// The key the account had there.
    pub account: String,
    /// Whether what is kept is of another app at the service than the source runs with now, so that the source
    /// does not take it for a sign-in. Only the program that links the source's plugin can tell.
    pub of_another_app: bool,
}

/// What the program keeps of sign-ins, whoever they are of (D181 of the plan of 0.4). The node asks it for the
/// sign-ins that nothing uses, since no plugin runs for an account or a source that left the configuration, and
/// has it forget one that a person asks to remove. The program that runs the node gives it one if it keeps
/// sign-ins. It may ask its plugins whose sign-ins they are; the node calls it behind the boundary of the plugins
/// (F-PLG-4), and a panic in it answers as an error that says what the panic said.
pub trait KeptSignIns {
    /// Every sign-in something is kept of.
    fn kept(&self) -> Result<Vec<KeptSignIn>, String>;
    /// Forgets what is kept of a sign-in; says whether something was kept.
    fn forget(&self, source: &str, account: &str) -> Result<bool, String>;
}

/// The step of the history a change made: its identifier, and the lines of the household's documents it made and took
/// away, as a unified diff without the lines around them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stepped {
    pub id: String,
    pub patch: String,
    /// Whether a line the patch makes or takes away is a line of an entry of a profile the caller may not be told of,
    /// in a map keyed by profiles, before or after the step ([`Previewed::shows_withheld`]).
    pub shows_withheld: bool,
}

/// What a change would change, nothing written ([`Configuration::preview`]): the lines of the household's documents
/// it would make and take away, as a unified diff without the lines around them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Previewed {
    pub patch: String,
    /// Whether a line the patch makes or takes away is one of the lines an entry of a profile the caller may not be
    /// told of is written on, in a map keyed by profiles, before or after the change: from its key's line to its
    /// value's last, as the documents' reader finds them, so that a line in flow style that holds such an entry beside
    /// what the change rewrites is known by where the entry is written, not by the line's words.
    pub shows_withheld: bool,
}

/// What changes the household's configuration documents and keeps the history of their changes (ADR 0005,
/// ADR 0044). The program that runs the node gives it one if it reads the configuration from files: changing it needs
/// the files and the plugins, which are the program's.
pub trait Configuration {
    /// Makes the edits in the household's documents and has the node apply what results, as one step of the
    /// history made by `author`, or changes nothing. Answers the step, or nothing for a change that changed no
    /// document.
    fn change(
        &mut self,
        node: &mut Node,
        change: &jukelet_api::config::Change,
        author: Author,
    ) -> Result<Option<Stepped>, jukelet_api::error::Error>;
    /// What the edits would change in the household's documents, nothing written, once the configuration that results
    /// is found valid as a whole: the lines they make and take away, as a unified diff without the lines around them.
    fn preview(
        &mut self,
        node: &Node,
        edits: &[jukelet_api::config::Edit],
    ) -> Result<Previewed, jukelet_api::error::Error>;
    /// The configuration as its layers write it, merged, and what the defaults and the packs say below the
    /// household's documents, for the commands that change it one thing at a time.
    fn written(
        &mut self,
        node: &Node,
    ) -> Result<crate::config::commands::Layered, jukelet_api::error::Error>;
    /// What the household's documents override of the packs and the defaults. It is given the node, whose
    /// configuration says whether what was listed before still holds; the node's thread should not read files for
    /// every question.
    fn overrides(
        &mut self,
        node: &Node,
    ) -> Result<jukelet_api::config::Overridden, jukelet_api::error::Error>;
    /// The configuration as the documents say it now, with where each value is written, before what a caller is not
    /// shown is left out of it ([`crate::config::editor::Editor::current`]). It is given the node, whose configuration
    /// says whether the history is kept.
    fn current(
        &mut self,
        node: &Node,
    ) -> Result<jukelet_api::config::Current, jukelet_api::error::Error>;
    /// The steps of the history after the step `after`, oldest first.
    fn history(
        &mut self,
        node: &Node,
        after: Option<&str>,
    ) -> Result<jukelet_api::config::Steps, jukelet_api::error::Error>;
    /// The last step of `who` that is not taken back, of the session `session` if it names one, with the paths it
    /// edited: what `config.undo` takes back.
    fn last_step(
        &mut self,
        who: &jukelet_api::audit::Who,
        session: Option<&str>,
    ) -> Result<(String, Vec<Vec<String>>), jukelet_api::error::Error>;
    /// Takes back steps of the history and has the node apply what results, as one step made by `author`, or changes
    /// nothing.
    fn take_back(
        &mut self,
        node: &mut Node,
        steps: TakeBack,
        author: Author,
    ) -> Result<(), jukelet_api::error::Error>;
    /// Deletes every step of the history; a node that keeps it begins it again from the documents as they are.
    fn delete_history(&mut self, node: &Node) -> Result<(), jukelet_api::error::Error>;
    /// The folder of the household's documents, within which the name of a document is judged for whether it names a
    /// profile, without the folder's own path; nothing where it is not known, and then only a document's file name is.
    fn folder(&self) -> Option<std::path::PathBuf> {
        None
    }
}

/// Who made a step of the history of the configuration, and how (ADR 0044).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    /// The caller of the API who made it; nothing for what the node did itself.
    pub who: Option<jukelet_api::audit::Who>,
    pub how: jukelet_api::config::StepKind,
    pub session: Option<String>,
    pub description: Option<String>,
    /// The paths of the step's edits that only take away a reference to what it removes, as `tile.remove` takes the
    /// tile out of a profile's hidden tiles (D596): kept with the step, so that `config.undo` asks no more of its
    /// caller for them than the step asked.
    pub references: Vec<Vec<String>>,
}

/// Which steps of the history of the configuration to take back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TakeBack {
    /// One step, by its identifier: `config.undo` and `config.revert`.
    One(String),
    /// The step and every later one, newest first: `config.restore`.
    Since(String),
}

/// Something a plugin reported, with the plugin it came from.
enum Report {
    DevicesChanged(Origin),
    /// A key of a surface's device went down (`down`) or came up.
    Key {
        surface: usize,
        device: String,
        row: u8,
        column: u8,
        down: bool,
    },
    Transport {
        output: usize,
        device: String,
        play: u64,
        state: Reported,
    },
    Volume {
        output: usize,
        device: String,
        percent: u8,
    },
    Position {
        output: usize,
        device: String,
        play: u64,
        position: Position,
    },
    Metadata {
        output: usize,
        device: String,
        play: u64,
        metadata: NowPlaying,
    },
    Foreign {
        output: usize,
        device: String,
        playing: Option<ForeignReported>,
    },
}

#[derive(Clone, Copy)]
enum Origin {
    Output(usize),
    Surface(usize),
}

/// What the plugins reported and the node has not handled yet. The sinks of the instances share it, and may report
/// from the thread an instance lives on (ADR 0042).
#[derive(Clone, Default)]
struct Queue(Arc<std::sync::Mutex<VecDeque<Report>>>);

impl Queue {
    fn push(&self, report: Report) {
        self.reports().push_back(report);
    }

    fn pop(&self) -> Option<Report> {
        self.reports().pop_front()
    }

    /// The reports. A panic while the lock was held leaves nothing half done: each change is one push or one pop.
    fn reports(&self) -> std::sync::MutexGuard<'_, VecDeque<Report>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The host's side of one plugin instance: what the plugin reports goes into the node's queue and is handled
/// at the next `pump`, so a plugin never calls into the core.
struct Sink {
    queue: Queue,
    origin: Origin,
}

impl HostEvents for Sink {
    fn devices_changed(&mut self) {
        self.queue.push(Report::DevicesChanged(self.origin));
    }

    /// The core forms the gestures from the moments a key goes down and comes up (F-ACT-7).
    fn key_down(&mut self, device: String, row: u8, column: u8) {
        if let Origin::Surface(surface) = self.origin {
            self.queue.push(Report::Key {
                surface,
                device,
                row,
                column,
                down: true,
            });
        }
    }

    fn key_up(&mut self, device: String, row: u8, column: u8) {
        if let Origin::Surface(surface) = self.origin {
            self.queue.push(Report::Key {
                surface,
                device,
                row,
                column,
                down: false,
            });
        }
    }

    fn transport_changed(&mut self, device: String, play: u64, state: Reported) {
        if let Origin::Output(output) = self.origin {
            self.queue.push(Report::Transport {
                output,
                device,
                play,
                state,
            });
        }
    }

    /// The position goes to the core, for the progress of the session's owner (row D2 of the plan for 0.2).
    fn position_changed(&mut self, device: String, play: u64, position: Position) {
        if let Origin::Output(output) = self.origin {
            self.queue.push(Report::Position {
                output,
                device,
                play,
                position,
            });
        }
    }

    /// What a device says it plays within a request, as the song a radio station names, goes to the core for "what's
    /// this song?" (F-ACT-8).
    fn metadata_changed(&mut self, device: String, play: u64, metadata: NowPlaying) {
        if let Origin::Output(output) = self.origin {
            self.queue.push(Report::Metadata {
                output,
                device,
                play,
                metadata,
            });
        }
    }

    fn volume_changed(&mut self, device: String, percent: u8) {
        if let Origin::Output(output) = self.origin {
            self.queue.push(Report::Volume {
                output,
                device,
                percent,
            });
        }
    }

    /// What someone else plays on a device goes to the core, which shows it without an owner and lets a station pause
    /// it (F-SES-8, contract 0.12).
    fn foreign_changed(&mut self, device: String, playing: Option<ForeignReported>) {
        if let Origin::Output(output) = self.origin {
            self.queue.push(Report::Foreign {
                output,
                device,
                playing,
            });
        }
    }
}

/// What a source's calls said about signing in since the host last asked ([`Watched::take_said`]).
#[derive(Debug, Default, PartialEq, Eq)]
struct SignInSaid {
    /// A call was answered `authorisation-needed`: the source's accounts are worth asking for.
    refused: bool,
    /// Whether the source as a whole asks for a sign-in: it does once more than one call was refused with none
    /// answered meanwhile, and does not any more once a call is answered. Nothing if neither happened.
    out: Option<bool>,
}

/// A source's plugin, with what it last answered about signing in: every call of the host passes through here, so
/// that an answer `authorisation-needed` to any of them is heeded, whatever asked (F-SRC-9).
///
/// A refusal is of the call it answers, not of the source: one item that only one account can read refuses while
/// the others answer, and a call that names an account that is not signed in is refused by the contract (0.11),
/// which says nothing of the source's other accounts. The source as a whole counts as asking for a sign-in only when
/// different calls that named no account, or one the source says is signed in, were refused and none was answered
/// since.
///
/// A source whose service asked to be left alone is not asked what the host asks of its own accord or for browsing;
/// what a press to play needs is asked all the same (`through`), since a source may hold its exploration back to
/// keep playback going, and refuses a play itself when its service really said to wait. Once it refused such a call
/// itself, it is not asked for a play either until the seconds it said have passed (`held`).
struct Watched {
    inner: Contained<dyn Source>,
    /// The plugin of the source, by which its items are identified, and the node's cache: what the source says of
    /// how long an item may be kept is noted there with every item it answers with, whatever asked
    /// ([`Cache::lifetime`]).
    kind: Slug,
    cache: Option<Cache>,
    /// The accounts the source last said are signed in.
    signed_in: BTreeSet<String>,
    /// Whether the calls made now are what a press to play needs: they are not held back by a wait.
    through: bool,
    /// How much longer the source is not asked for a play either: it answered `rate-limited` itself to a call that a
    /// press to play needed.
    held: Duration,
    /// Whether a call was answered `authorisation-needed` since the host last took this.
    refused: bool,
    /// Whether a call was answered with what it asked for since the host last took this.
    answered: bool,
    /// The calls refused since a call was last answered, each once, but for those of `own`.
    streak: BTreeSet<String>,
    /// The calls that were refused while others were answered: they refuse on their own, and say nothing of the
    /// source, until they are answered.
    own: BTreeSet<String>,
    /// How much longer the source's service asked to be left alone: a call answered `rate-limited` says for how
    /// long, and until then no call that would ask the service reaches the plugin (D172 of `plan-0.4.md`). The time
    /// is the node's ([`Node::advance`]).
    wait: Duration,
    /// The seconds of a wait that began since the host last took this, for its log.
    wait_begun: Option<u32>,
}

/// The longest a source is left alone for one answer `rate-limited`: a plugin that names a longer wait, or a wrong
/// one, is asked again after a day at the latest.
const LONGEST_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

impl Watched {
    fn note<T>(
        &mut self,
        account: &Option<String>,
        what: &str,
        answer: Result<T, PluginError>,
    ) -> Result<T, PluginError> {
        let call = call_of(account, what);
        match &answer {
            Ok(_) => {
                self.answered = true;
                self.own.remove(&call);
            }
            Err(PluginError::AuthorisationNeeded) => {
                self.refused = true;
                // A call for an account that is not signed in is refused as the contract says: it tells nothing of
                // whether the source answers its other accounts.
                let of_the_account =
                    (account.as_ref()).is_some_and(|account| !self.signed_in.contains(account));
                if !of_the_account && !self.own.contains(&call) {
                    self.streak.insert(call);
                }
            }
            // The service asks to be left alone: at least a second, so that a plugin that says 0 is not asked in a
            // loop.
            Err(PluginError::RateLimited(seconds)) => {
                let asked = Duration::from_secs(u64::from(*seconds).max(1)).min(LONGEST_WAIT);
                if self.wait.is_zero() {
                    self.wait_begun = Some(asked.as_secs() as u32);
                }
                self.wait = self.wait.max(asked);
                if self.through {
                    self.held = self.held.max(asked);
                }
            }
            Err(_) => {}
        }
        answer
    }

    /// How many seconds the source's service still asks to be left alone, rounded up, if it does.
    fn wait_left(&self) -> Option<u32> {
        (!self.wait.is_zero())
            .then(|| (self.wait.as_secs() + u64::from(self.wait.subsec_nanos() > 0)) as u32)
    }

    /// While the source's service asked to be left alone, the answer to a call that would ask it: `rate-limited`
    /// with the seconds left, without the plugin being asked. What a press to play needs is asked all the same,
    /// unless the source itself refused such a call and the seconds it said have not passed.
    ///
    /// Such a call is answered with the seconds the source itself said, which may be fewer than those of the wait as a
    /// whole: a press waits them out if they are few (D231).
    fn waiting(&self) -> Result<(), PluginError> {
        let seconds = |left: Duration| (left.as_secs() + u64::from(left.subsec_nanos() > 0)) as u32;
        match self.wait_left() {
            Some(_) if self.through && !self.held.is_zero() => {
                Err(PluginError::RateLimited(seconds(self.held)))
            }
            Some(left) if !self.through => Err(PluginError::RateLimited(left)),
            _ => Ok(()),
        }
    }

    /// Notes for the cache how long the source lets each of `items` be kept.
    fn heed_lifetimes<'a>(
        &self,
        items: impl IntoIterator<Item = &'a jukelet_plugin_api::types::Item>,
    ) {
        if let Some(cache) = &self.cache {
            for item in items {
                cache.lifetime(ItemId::derive(&self.kind, &item.external), item.cache_for);
            }
        }
    }

    /// Time went by: a wait the service asked for gets shorter.
    fn elapse(&mut self, elapsed: Duration) {
        self.wait = self.wait.saturating_sub(elapsed);
        self.held = self.held.saturating_sub(elapsed);
    }

    /// What the calls since this was last asked said about signing in.
    fn take_said(&mut self) -> SignInSaid {
        let out = match self.answered {
            // What was refused beside an answer is refused on its own.
            true => {
                self.own.append(&mut self.streak);
                Some(false)
            }
            false if self.streak.len() > 1 => Some(true),
            false => None,
        };
        let refused = self.refused;
        (self.refused, self.answered) = (false, false);
        SignInSaid { refused, out }
    }
}

impl Source for Watched {
    fn roots(
        &mut self,
        account: Option<String>,
    ) -> Result<Vec<jukelet_plugin_api::types::Item>, PluginError> {
        self.waiting()?;
        let answer = self.inner.roots(account.clone());
        if let Ok(items) = &answer {
            self.heed_lifetimes(items);
        }
        self.note(&account, "roots", answer)
    }

    fn get(
        &mut self,
        id: String,
        account: Option<String>,
    ) -> Result<jukelet_plugin_api::types::Item, PluginError> {
        self.waiting()?;
        let answer = self.inner.get(id.clone(), account.clone());
        self.heed_lifetimes(&answer);
        self.note(&account, &format!("item {id}"), answer)
    }

    fn children(
        &mut self,
        id: String,
        page: jukelet_plugin_api::types::Page,
        account: Option<String>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, PluginError> {
        self.waiting()?;
        let answer = self.inner.children(id.clone(), page, account.clone());
        if let Ok(page) = &answer {
            self.heed_lifetimes(&page.items);
        }
        self.note(&account, &format!("children {id}"), answer)
    }

    fn forms(
        &mut self,
        id: String,
        account: Option<String>,
    ) -> Result<Vec<jukelet_plugin_api::types::PlayableForm>, PluginError> {
        self.waiting()?;
        // An item's forms are asked with the item: one call, as far as a sign-in goes.
        let answer = self.inner.forms(id.clone(), account.clone());
        self.note(&account, &format!("item {id}"), answer)
    }

    fn artwork(
        &mut self,
        id: String,
        account: Option<String>,
    ) -> Result<jukelet_plugin_api::types::Picture, PluginError> {
        self.waiting()?;
        let answer = self.inner.artwork(id.clone(), account.clone());
        self.note(&account, &format!("artwork {id}"), answer)
    }

    fn search(
        &mut self,
        query: String,
        kinds: Vec<jukelet_plugin_api::types::ItemKind>,
        page: jukelet_plugin_api::types::Page,
        account: Option<String>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, PluginError> {
        self.waiting()?;
        let answer = self.inner.search(query, kinds, page, account.clone());
        if let Ok(page) = &answer {
            self.heed_lifetimes(&page.items);
        }
        self.note(&account, "search", answer)
    }

    fn set_favourite(
        &mut self,
        id: String,
        favourite: bool,
        account: Option<String>,
    ) -> Result<(), PluginError> {
        // A mark is asked as a press to play is, since a listener pressed for it; and what it answers
        // `rate-limited` holds back the marks of its account only (the node's kept marks), not the source.
        let through = std::mem::replace(&mut self.through, true);
        let waiting = self.waiting();
        self.through = through;
        waiting?;
        match (self.inner).set_favourite(id.clone(), favourite, account.clone()) {
            Err(PluginError::RateLimited(seconds)) => Err(PluginError::RateLimited(seconds)),
            answer => self.note(&account, &format!("favourite {id}"), answer),
        }
    }

    /// Answered from what the plugin knows, without its service: it says nothing of whether the service answers.
    fn accounts(&mut self) -> Result<Vec<jukelet_plugin_api::source::AccountState>, PluginError> {
        let answer = self.inner.accounts();
        if let Ok(states) = &answer {
            self.signed_in = (states.iter())
                .filter(|state| state.authorised)
                .map(|state| state.account.clone())
                .collect();
        }
        answer
    }

    /// Answered from what the plugin knows, as its accounts are.
    fn redirect_address(&mut self) -> Result<Option<String>, PluginError> {
        self.inner.redirect_address()
    }

    /// A sign-in says nothing of whether the source's calls are answered.
    fn begin_auth(
        &mut self,
        account: String,
        state: String,
    ) -> Result<jukelet_plugin_api::source::AuthBegun, PluginError> {
        self.inner.begin_auth(account, state)
    }

    fn continue_auth(
        &mut self,
        account: String,
        input: String,
    ) -> Result<jukelet_plugin_api::source::SignedIn, jukelet_plugin_api::source::AuthError> {
        self.inner.continue_auth(account, input)
    }

    fn end_auth(&mut self, account: String) -> Result<(), PluginError> {
        self.inner.end_auth(account)
    }

    fn tree(&mut self) -> Option<&mut dyn jukelet_plugin_api::tree_provider::TreeProvider> {
        match self.inner.tree() {
            Some(_) => Some(self),
            None => None,
        }
    }
}

impl jukelet_plugin_api::tree_provider::TreeProvider for Watched {
    fn roots(
        &mut self,
        account: Option<String>,
    ) -> Result<Vec<jukelet_plugin_api::tree_provider::Node>, PluginError> {
        self.waiting()?;
        let answer = (self.inner.tree()).map_or(Err(PluginError::NotSupported), |tree| {
            tree.roots(account.clone())
        });
        self.note(&account, "tree", answer)
    }

    fn child_nodes(
        &mut self,
        key: String,
        page: jukelet_plugin_api::types::Page,
        account: Option<String>,
    ) -> Result<jukelet_plugin_api::tree_provider::NodePage, PluginError> {
        self.waiting()?;
        let (what, named) = (format!("nodes {key}"), account.clone());
        let answer = (self.inner.tree()).map_or(Err(PluginError::NotSupported), |tree| {
            tree.child_nodes(key, page, account)
        });
        self.note(&named, &what, answer)
    }

    fn entries(
        &mut self,
        key: String,
        page: jukelet_plugin_api::types::Page,
        account: Option<String>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, PluginError> {
        self.waiting()?;
        let (what, named) = (format!("entries {key}"), account.clone());
        let answer = (self.inner.tree()).map_or(Err(PluginError::NotSupported), |tree| {
            tree.entries(key, page, account)
        });
        if let Ok(page) = &answer {
            self.heed_lifetimes(&page.items);
        }
        self.note(&named, &what, answer)
    }

    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: jukelet_plugin_api::types::Page,
        account: Option<String>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, PluginError> {
        self.waiting()?;
        let (what, named) = (format!("entries {key}"), account.clone());
        let answer = (self.inner.tree()).map_or(Err(PluginError::NotSupported), |tree| {
            tree.entries_by_prefix(key, prefix, page, account)
        });
        if let Ok(page) = &answer {
            self.heed_lifetimes(&page.items);
        }
        self.note(&named, &what, answer)
    }
}

/// A call as [`Watched::note`] tells calls apart: what is asked, and for which account, as a refusal is of both.
fn call_of(account: &Option<String>, what: &str) -> String {
    match account {
        Some(account) => format!("{what} for {account}"),
        None => what.to_owned(),
    }
}

struct SourceInstance {
    /// What the configuration says of the instance, to tell whether a new configuration changes it.
    instance: config::SourceInstance,
    plugin: Watched,
    /// What exploration may still ask of it (D118).
    budget: Budget,
    /// The requests its plugin made of its service through the node's HTTPS client, as far as the program counts
    /// them (D172).
    requests: crate::http::Requests,
}

impl SourceInstance {
    fn new(
        instance: config::SourceInstance,
        plugin: Contained<dyn Source>,
        requests: crate::http::Requests,
        cache: Option<Cache>,
    ) -> Self {
        let budget = Budget::new(instance.requests_per_second);
        Self {
            plugin: Watched {
                inner: plugin,
                kind: instance.plugin.clone(),
                cache,
                signed_in: BTreeSet::new(),
                through: false,
                held: Duration::ZERO,
                refused: false,
                answered: false,
                streak: BTreeSet::new(),
                own: BTreeSet::new(),
                wait: Duration::ZERO,
                wait_begun: None,
            },
            instance,
            budget,
            requests,
        }
    }
}

/// What a source said of an account beside whether it is signed in: when its sign-in runs out, why it is not
/// kept, and why the source cannot say when it runs out.
type AccountSaid = (Option<u64>, Option<String>, Option<String>);

/// The tiles held back for a surface while what it is to show is described: its screen, page, pages and tiles.
type Held = (ScreenId, usize, usize, Vec<Tile>);

/// Why the store did not take a batch, and the core's writes it held: none for a journal of the node's own.
type NotKept = (String, Vec<jukelet_core::storage::Write>);

/// How long before a sign-in runs out the node says so (S-19, D175 of `plan-0.4.md`).
const SIGN_IN_ENDS_SOON: Duration = Duration::from_secs(21 * 24 * 60 * 60);

/// Whether two instances of a source run the same plugin with the same settings: one that differs only in its
/// requests a second keeps its plugin, and what the plugin holds.
fn same_plugin(one: &config::SourceInstance, other: &config::SourceInstance) -> bool {
    // A plugin is made with the keys of its accounts and the default one (`Plugins::source_of`); what people call
    // an account is the node's own.
    one.plugin == other.plugin
        && one.settings == other.settings
        && one.accounts.keys().eq(other.accounts.keys())
        && one.default_account() == other.default_account()
}

/// The requests that the calls of exploration may still make of a source (A-6, D118): a bucket that fills at the
/// source's requests a second, up to one second of them. A page asked of a tree or of a container is one request;
/// the forms of the entries a page listed are not counted, as the source has them from the page. A page is asked only
/// while a request is left; a node's listing that runs out goes on from the page it left off when the bucket fills. The
/// entries of a container are listed whole once begun, up to five pages, as they are not listed page by page: the
/// bucket goes below empty, and what it took over is paid before the next listing starts.
#[derive(Debug)]
struct Budget {
    rate: f64,
    left: f64,
}

impl Budget {
    fn new(rate: core::num::NonZeroU16) -> Self {
        let rate = f64::from(rate.get());
        Self { rate, left: rate }
    }

    fn set_rate(&mut self, rate: core::num::NonZeroU16) {
        self.rate = f64::from(rate.get());
        self.left = self.left.min(self.rate);
    }

    fn fill(&mut self, elapsed: Duration) {
        self.left = (self.left + self.rate * elapsed.as_secs_f64()).min(self.rate);
    }

    /// Whether a listing may start now.
    fn open(&self) -> bool {
        self.left >= 1.0
    }

    fn spend(&mut self) {
        self.left -= 1.0;
    }
}

struct OutputInstance {
    key: ConfigKey,
    instance: PluginInstance,
    plugin: Contained<dyn Output>,
    /// The attached devices: the plugin's identifier and the key the core knows the device by.
    devices: BTreeMap<String, ConfigKey>,
    /// What each attached device declared it accepts, so that a change of it is seen.
    declared: BTreeMap<String, AcceptedForms>,
    /// What each attached device is called, as the plugin last said (`node.devices`).
    names: BTreeMap<String, String>,
}

struct SurfaceInstance {
    /// The station whose surface it is.
    station: ConfigKey,
    instance: PluginInstance,
    /// Where the instance is among the station's surfaces: its plugin and how many instances of that plugin come
    /// before it, as `virtual-surface/1`. With the device it is the name the core knows a surface by, so that
    /// two instances whose devices have the same identifier, as virtual surfaces do, keep their own places,
    /// and an instance that a change replaces in its place gives its devices the same names.
    place: String,
    plugin: Contained<dyn Surface>,
    devices: BTreeMap<String, (SurfaceId, KeyGrid)>,
    /// What each attached device is called, as the plugin last said (`node.devices`).
    names: BTreeMap<String, String>,
}

/// What the node says in its log, in its order: what went wrong or was done, and the lines that follow a press
/// (NF-OBS-2), marked, which a program prints with the others and [`Node::take_log`] leaves out. Every address in a
/// line is shown without what grants access to it ([`jukelet_plugin_api::log::text`]), also one that the reason a
/// plugin or a library gave for a failure holds.
///
/// A program that never takes the lines that follow presses, as one that calls only [`Node::take_log`], keeps the
/// last [`Log::TRACED`] of them.
#[derive(Default)]
struct Log {
    lines: Vec<(bool, String)>,
    /// How many of `lines` follow a press, and how many such lines were left out since the lines were last taken.
    traced: usize,
    left_out: usize,
}

impl Log {
    fn of(lines: Vec<String>) -> Self {
        let mut log = Self::default();
        log.extend(lines);
        log
    }

    fn push(&mut self, line: String) {
        if contain::repeats_a_failure(&line) {
            return;
        }
        self.lines
            .push((false, jukelet_plugin_api::log::text(&line)));
    }

    /// How many lines that follow presses are kept until they are taken.
    const TRACED: usize = 2_000;

    /// A line that follows a press.
    fn trace(&mut self, line: String) {
        if contain::repeats_a_failure(&line) {
            return;
        }
        if self.traced >= Self::TRACED
            && let Some(first) = self.lines.iter().position(|(traced, _)| *traced)
        {
            self.lines.remove(first);
            self.traced -= 1;
            self.left_out += 1;
        }
        self.lines
            .push((true, jukelet_plugin_api::log::text(&line)));
        self.traced += 1;
    }

    /// The lines since the last call, each with whether it follows a press; first, if lines were left out, a line
    /// that says how many.
    fn take(&mut self) -> Vec<(bool, String)> {
        let mut lines = Vec::new();
        if self.left_out > 0 {
            let line = format!(
                "{} lines that follow presses were not taken in time and are left out",
                self.left_out
            );
            lines.push((true, line));
        }
        lines.append(&mut self.lines);
        self.traced = 0;
        self.left_out = 0;
        lines
    }
}

impl Extend<String> for Log {
    fn extend<T: IntoIterator<Item = String>>(&mut self, lines: T) {
        for line in lines {
            self.push(line);
        }
    }
}

/// A running node.
pub struct Node {
    core: Core,
    /// Where the core's state is kept (ADR 0006): the state database in the node's state folder, or memory.
    store: Box<dyn Store>,
    /// The PINs of the profiles, kept in the node's state folder (D26); none without one.
    identity: Option<Arc<Identity>>,
    /// What the program keeps of sign-ins, if it keeps any.
    kept_sign_ins: Option<Box<dyn KeptSignIns>>,
    /// Why what is kept of sign-ins could not be read when the node last looked, if it could not: said once.
    kept_unread: Option<String>,
    /// The answers of the PIN checks, which run one at a time on a thread of their own; whether one runs, and those
    /// that wait for it, in the order they were asked for: one for each station at most that the core still waits for.
    pins: (mpsc::Sender<Input>, mpsc::Receiver<Input>),
    /// The answers of the HTTP requests of rules, each sent on a thread of its own, and how many are on their way.
    requests: (mpsc::Sender<Input>, mpsc::Receiver<Input>),
    sending: Arc<std::sync::atomic::AtomicUsize>,
    /// How many requests were sent whose answers the node has not taken yet.
    unanswered: usize,
    /// The core's messages in each of their languages, as the node says them (ADR 0034).
    messages: Result<Messages, String>,
    /// The engines that make the sound of what the node says, and the sounds they made (F-ACT-11).
    speech: Speech<Sound>,
    /// The folder of the configuration, that the files it names are relative to.
    config_folder: Option<PathBuf>,
    /// Whether the sounds of the texts said without values are to be asked for ahead of time, since the
    /// configuration or the folder of the sounds changed; how many times they were; and whether those last asked for
    /// are still wanted.
    ahead_due: bool,
    ahead_asked: u64,
    ahead_wanted: Arc<std::sync::atomic::AtomicBool>,
    /// The reasons why sounds of the current batch made ahead failed that the log has said, so that each is said once.
    ahead_failed: BTreeSet<String>,
    /// The entries of history that `history.list` found it cannot read and the log has said, by profile and position,
    /// so that each is said once however often it is read.
    unreadable_history: BTreeSet<(ConfigKey, u64)>,
    /// What keeping history only as long as the household says, and purging what was deleted, has under way.
    keeping: crate::history::trim::Keeping,
    /// The recordings that cannot be played, by language and text, with why, as last said in the log.
    unplayable: BTreeMap<(Language, String), String>,
    /// The number of the last sound asked for, by the output and the kind of its announcement: a newer one of a kind
    /// takes the place of one still being made, as it does of one that waits for the output.
    speaking: BTreeMap<(ConfigKey, String), (u64, Arc<std::sync::atomic::AtomicBool>)>,
    /// How many sounds were asked for.
    asked: u64,
    /// When the totals of the histories are made, and what a fold under way has left (ADR 0017).
    folding: crate::history::fold::Schedule,
    /// The writes that may wait, as the interaction records (ADR 0017), and the running time at which the first of
    /// them came: kept in one batch [`SOON`] after it.
    soon: Vec<jukelet_core::storage::Write>,
    soon_since: Duration,
    /// Whether the log said that a batch of writes that may wait was lost, so that it says it once until one is kept.
    soon_lost: bool,
    checking: bool,
    waiting: VecDeque<PinJob>,
    /// Whether the node gives the core what it kept before, when a lock that comes back is not a new one.
    restoring: bool,
    /// The profiles a press was refused for on each station while the lock that holds there now holds, journaled once
    /// each, so that someone who keeps pressing a refused key does not push the wrong PINs out of the journal (found
    /// by the review of A3).
    refused: BTreeSet<(ConfigKey, ConfigKey)>,
    /// Time that went by and has not been handed to the core yet.
    unspent: Duration,
    /// The clock the core's time service reads (ADR 0018), if the program gave the node one; the household's time zone;
    /// how long the node has run by the time it was told; and how long until the clock is read again.
    clock: Option<Box<dyn Clock>>,
    zone: Zone,
    running: Duration,
    read_clock_in: Duration,
    /// Where each item of the configuration is among its items, by its identifier: an item is looked up by it, so
    /// that what that costs does not grow with the number of items the household placed.
    placed: BTreeMap<ItemId, usize>,
    /// When its source last said each item the node knows, and for how long it lets the item be kept (D230): an item
    /// in sight is asked for again once that is over, or after [`DESCRIBE_EVERY`] when its source says no lifetime.
    said: BTreeMap<ItemId, SaidAt>,
    /// The items in sight whose sources could not say them, or have not answered yet, or do not have them, with when,
    /// by the time the node has run, they are asked for again.
    ask_after: BTreeMap<ItemId, Duration>,
    /// The items whose sources said they do not have them, which the core does not know.
    missing: BTreeSet<ItemId>,
    /// While the node describes the items that came into sight and that it knows nothing of, at a start or as a
    /// screen opens, the tiles the core gave each surface last, which are drawn once that is done.
    holding: Option<BTreeMap<SurfaceId, Held>>,
    /// The presses on items the node did not know, by the surface pressed, whose sources have not answered yet, with
    /// how long the node has waited; they are asked again as time goes by, for [`LISTING_WAIT`].
    describing: BTreeMap<SurfaceId, (ItemId, Duration)>,
    /// The entries queues go on to that the node did not know, by output, whose sources have not answered yet, with
    /// how long the node has waited; they are asked again as time goes by, for [`LISTING_WAIT`].
    describing_next: BTreeMap<ConfigKey, (ItemId, Duration)>,
    /// The rules of the clock the log said would play a `no-alarm` item, with the item: said once.
    alarms_said: BTreeSet<(ConfigKey, String)>,
    /// The items in sight when the node last looked at them ([`Node::look`]).
    sight: Vec<ItemId>,
    /// The items in sight and those to be played when the node last looked at them, and when, by the time the node
    /// has run, it must look again whatever changes: the first moment one of them is to be asked again.
    wanted: Vec<ItemId>,
    look_at_the_latest: Duration,
    /// The items of [`Self::wanted`] the node did not know and the cache had nothing of when it looked: the cache is
    /// not read for them again until they leave sight or the configuration changes, so that an item whose source
    /// cannot be asked does not cost a read of the card at every look.
    not_in_cache: BTreeSet<ItemId>,
    /// How many times the node looked at the items in sight and to be played ([`Node::looks`]).
    looks: usize,
    /// When the wait each source's service asked for ends, as the node's state keeps it ([`SERVICE_WAITS`]), in
    /// seconds since 1970 in UTC.
    kept_waits: BTreeMap<ConfigKey, i64>,
    /// The containers whose sources have not answered yet whether they have entries, by the surface whose press entered
    /// them, with how long the node has waited; they are asked again as time goes by.
    listing: BTreeMap<SurfaceId, (ItemId, Duration)>,
    /// The nodes of trees whose sources have not answered yet what is below them, by the surface whose press opened
    /// them, with how long the node has waited; they are asked again as time goes by.
    listing_nodes: BTreeMap<SurfaceId, (PendingNode, Duration)>,
    /// What the trees listed of the nodes that clients of the API explore (`tree.list`), the latest used last.
    browsing: Vec<browse::Browse>,
    /// The output and surface plugins of the program, as it last said, and what searched for the devices of those the
    /// configuration has no instance of (`node.devices`).
    findable: Vec<Findable>,
    searches: BTreeMap<(jukelet_api::node::DeviceKind, Slug), devices::Searched>,
    /// The links of ways to nodes that `tree.list` saw, each a node of a source's tree listing a child node.
    seen: Vec<browse::Seen>,
    /// The searches of nodes of trees by letters whose trees have not answered yet, by the surface whose press began
    /// them or typed their first letter, with how long the node has waited; they are asked again as time goes by.
    searching_nodes: BTreeMap<SurfaceId, (PendingSearch, Duration)>,
    /// The nodes shown whose trees have more to list, by the surface that opened them: the next page is asked when the
    /// surface comes near the end of what was listed (E3), and they are forgotten when the core lets the node go.
    further: BTreeMap<(SurfaceId, NodeAt), Further>,
    /// The nodes shown as the cache kept them whose sources have not answered yet, by the surface that opened them,
    /// with how long the node has waited: they are asked as time goes by while the core keeps them, whatever the
    /// surface opens meanwhile (D117).
    renewing: BTreeMap<(SurfaceId, NodeAt), (PendingNode, Duration)>,
    /// The nodes whose next page a surface came near while nothing was there to ask it: it is asked once it is.
    ahead: BTreeSet<(SurfaceId, NodeAt)>,
    /// The series whose source answered `timeout`, with how long they have been waited for.
    listing_series: BTreeMap<ConfigKey, Duration>,
    /// The favourites to mark at an account that could not be sent yet, and the waits sources asked for marks.
    marks: marks::Marks,
    /// The items whose artist's albums are listed for what plays after them, with the profile they play for, whose
    /// source answered `timeout`, by output and item, with how long they have been waited for.
    listing_artists: BTreeMap<(ConfigKey, ItemId), ArtistAwaited>,
    /// The items whose sources could not reach them, or had not answered yet, when they were last asked for.
    unreached: BTreeSet<ItemId>,
    /// Of [`Self::unreached`], the items whose sources said they could not reach them: their tiles are offline, with
    /// what the cache kept of them, if anything.
    away: BTreeSet<ItemId>,
    /// The persistent cache of what the sources said of their items (NF-OFF-3), if the program gave the node one.
    cache: Option<Cache>,
    /// The items described as the cache kept them, as their sources could not say them: asked for again.
    from_cache: BTreeSet<ItemId>,
    /// Where the artwork of items is on the network, as their sources said; an item with artwork that is not here
    /// has it from its source ([`Source::artwork`]), or from the cache.
    artwork_urls: BTreeMap<ItemId, String>,
    /// The items whose tiles were drawn without their artwork, which is not asked for yet.
    wanted_artwork: BTreeSet<ItemId>,
    /// What the log said of items whose sources refused their artwork, said again only when it changes.
    artwork_refused: BTreeMap<ItemId, String>,
    /// The connectivity service (ADR 0018), if the program gave the node one; without it the internet counts as there.
    probe: Option<Box<dyn Probe>>,
    /// What the core and the log were last told of the connections.
    told: Told,
    queue: Queue,
    /// The configuration the node runs.
    config: Config,
    /// The rules of the configuration that the last change replaced, which going back to it brings again: a rule that
    /// the node ran then is not one being saved (D204).
    replaced_rules: jukelet_core::rules::Rules,
    /// What changes the configuration through the API, if the program gave the node one.
    configuration: Option<Box<dyn Configuration>>,
    /// The JSON Schema of the configuration that `config.schema` answers: the core's, with the settings of the
    /// plugins the program has typed.
    schema: serde_json::Value,
    /// The change of the configuration a caller asked for, while the configuration makes it: written to the audit
    /// trail when the node is first asked to apply it (see [`Node::apply`]).
    tracing: Option<audit::Tracing>,
    /// Whether the operation being made is asked for an assistant over MCP (`jukelet-via: mcp`): a command that edits
    /// the documents then judges what it withholds as `config.get` does for one, every profile no station offers
    /// hidden ([`Node::operate_as`]).
    for_assistant: bool,
    sources: BTreeMap<ConfigKey, SourceInstance>,
    /// The output and surface instances, by a number that is never used twice: a plugin reports under its
    /// number, and what an instance that is gone still had to say is dropped.
    outputs: BTreeMap<usize, OutputInstance>,
    surfaces: BTreeMap<usize, SurfaceInstance>,
    next_instance: usize,
    next_surface: u32,
    /// The names that devices of two surface instances have, which the log said.
    clashing: BTreeSet<String>,
    /// The transformers this node runs (ADR 0015).
    transformers: Vec<Transformer>,
    fonts: FontSet,
    theme: Theme,
    /// What draws tiles: the renderer of ADR 0022. A test puts one that refuses in its place.
    renderer: Renderer,
    /// Where the server serves local files, if the node has a server. The host `0.0.0.0`, a server of every
    /// interface, stands for this machine's address on its local network, found each time a file is handed out.
    media_base: Option<String>,
    /// How this machine's address on its local network is found when a file is handed out. A test puts its own in
    /// place.
    find_address: Box<dyn Fn() -> Option<std::net::IpAddr>>,
    /// The secret of the names the node serves local files under.
    media_secret: [u8; 16],
    /// The local files and the HTTPS streams that were handed to an output as a plain HTTP stream, by the name they
    /// are served under. Only these are served: a file or a stream is reachable through the node once the household
    /// has played it, not before.
    media: HashMap<String, api::Media>,
    /// Rendered tiles by description, render profile and the number of the picture they show, if any, so that a
    /// tile is drawn once, with the hash of their pixels.
    rendered: HashMap<(Tile, Profile, Option<u64>), (Image, String)>,
    /// The pictures that tiles show, read off the node's thread.
    pictures: Pictures,
    /// The tiles each surface was last sent, so that a picture that arrives later is drawn on them.
    sent: BTreeMap<SurfaceId, Vec<Tile>>,
    /// What each key of a surface took: the hash of the rendered image and the shift it was moved by on its way to
    /// the device, which together say what the device was sent, so that a key is sent an image only when that
    /// changes (ADR 0022); nothing for a key that refused its last image, which is sent again.
    taken: BTreeMap<SurfaceId, Vec<Option<(String, Shift)>>>,
    /// Surfaces whose keys no tile is drawn for, because they are not square or are too large; said once each.
    undrawable: BTreeSet<SurfaceId>,
    /// Why the output refused the request it was just handed, for the log line of the start that failed.
    refusal: Option<String>,
    /// What someone else plays on each output, as the core last kept it from its plugin's reports, until a request of
    /// Jukelet's takes the output from it or the output attaches again or goes.
    elsewhere: BTreeMap<ConfigKey, jukelet_core::Foreign>,
    /// Every image a surface was sent, by the hash of its pixels, for clients that show surfaces themselves.
    images: HashMap<String, Image>,
    /// The items of the configuration, as their sources described them when they were asked.
    items: BTreeMap<ItemId, Item>,
    /// The titles of the items the node knows.
    titles: BTreeMap<ItemId, String>,
    /// Where the entries of containers that sources listed are: their source and their identifier there, so that an
    /// entry that is itself a container can be listed in turn.
    entries_at: BTreeMap<ItemId, (ConfigKey, String)>,
    /// The account each of those entries was listed for, of the entries of sources with accounts: an entry of one
    /// account's own library is asked for again, as for its picture, with that account (contract 0.11).
    listed_for: BTreeMap<ItemId, String>,
    /// Whether each account of a source that the configuration gives accounts is signed in, as the source last said
    /// (F-SRC-9); an account the source does not name is not. A source that has not said is not here, and none of
    /// its accounts waits for a sign-in.
    accounts: BTreeMap<ConfigKey, BTreeMap<Slug, bool>>,
    /// What each source last said of an account beside whether it is signed in: when its sign-in runs out, in
    /// seconds since 1970, and why it is not kept (contract 0.10). Only what a notice is made of is kept.
    accounts_said: BTreeMap<ConfigKey, BTreeMap<Slug, AccountSaid>>,
    /// The redirect address each source with accounts last said, as `node.overview` names it.
    redirects: BTreeMap<ConfigKey, String>,
    /// How long until the sources are asked for their accounts again.
    accounts_in: Duration,
    /// Whether a source answered that it needs a sign-in since the sources were asked for their accounts: they are
    /// asked at the next tick.
    accounts_now: bool,
    /// Why a source did not say its accounts when it was last asked, said in the log once.
    accounts_unsaid: BTreeMap<ConfigKey, String>,
    /// The sign-ins the node began and waits for, with their states.
    sign_ins: sign_ins::SignIns,
    /// The accounts of the configuration that their source did not name when it was last asked, said in the log
    /// once: a sign-in cannot mend them, only the configuration or the plugin.
    accounts_unknown: BTreeMap<ConfigKey, BTreeSet<Slug>>,
    /// The sources that last answered a call with `authorisation-needed`, until they answer one again.
    refusing: BTreeSet<ConfigKey>,
    /// Of those, the ones the log named because none of their accounts explained the refusal.
    refusing_said: BTreeSet<ConfigKey>,
    /// The items of the configuration that their sources last answered `authorisation-needed` for, each for itself.
    unsigned_items: BTreeSet<ItemId>,
    /// What the core was last told of the sign-ins of the sources.
    told_accounts: Vec<SourceSignIns>,
    /// What each surface shows, as the API describes it.
    screens: BTreeMap<SurfaceId, Shown>,
    /// What each attached output plays of Jukelet's, as the API describes it.
    playing: BTreeMap<ConfigKey, Option<Now>>,
    /// The instances that failed, with when each is made anew ([`Node::make_anew`]).
    restarts: BTreeMap<contain::Named, contain::Restarts>,
    /// What the devices of each output, by its key, were left playing when an instance of the output failed.
    left_playing: BTreeMap<ConfigKey, contain::LeftPlaying>,
    /// Whether the node shuts down: it makes no failed instance anew.
    shutting_down: bool,
    /// The calls made with tokens that the audit trail does not have yet, by user, token and command.
    token_uses: users::TokenUses,
    /// What the clients of the stream were last told about each output's playback.
    published: BTreeMap<ConfigKey, Option<Now>>,
    /// Each station's profiles as clients of the stream were last told them.
    published_profiles: BTreeMap<ConfigKey, jukelet_api::station::Profiles>,
    /// The volume of each output, as clients of the stream were last told it.
    published_volumes: BTreeMap<ConfigKey, Option<u8>>,
    /// Each station's modes as clients of the stream were last told them.
    published_modes: BTreeMap<ConfigKey, jukelet_api::station::Modes>,
    /// The address of the stream each output was last handed, for outputs that are played by a client.
    streams: BTreeMap<ConfigKey, String>,
    /// What changed for clients of the API since they last asked.
    changes: Vec<stream::Event>,
    /// The integrations, by their keys (F-ACT-12).
    integrations: BTreeMap<ConfigKey, integrations::IntegrationInstance>,
    /// How many of `changes` the integrations were handed, and the changes they were not handed before the clients
    /// of the API took them.
    handed: usize,
    unhanded: Vec<stream::Event>,
    /// The state the node last reported of each surface, output and station, in the order they were first reported.
    reported: Vec<(jukelet_api::stream::Topic, stream::Event)>,
    /// What the integrations were shown last of each of them, which a new integration is handed first.
    shown_to_integrations: Vec<integrations::ShownToIntegrations>,
    /// Whether the integrations are being stepped.
    integrating: bool,
    events: Vec<Event>,
    log: Log,
    /// Whether the log has the lines of its detailed level (NF-OBS-2): every key that goes down and up, every
    /// position an output says, and what the media server was asked.
    detailed: bool,
    /// What each output last said of how far its request played, for the log: the request, the position, and the
    /// node's running time then.
    heard: BTreeMap<ConfigKey, (PlayId, u64, Duration)>,
    /// What the log last said of someone else's playback on each output: an output that says the same again, as one
    /// that is polled says it at every poll, adds no line.
    foreign_said: BTreeMap<ConfigKey, String>,
    /// Where the users are kept (ADR 0023): the identity data of the state folder, or the node's memory.
    users: crate::users::Users,
    /// Where the setup of a node without users stands.
    setup: users::Setup,
    /// Lines for the console of the program that runs the node, as the setup code.
    console: Vec<String>,
    /// How the program last replaced the state database it found damaged at a start, for `node.overview`, and what
    /// clears that once someone read it.
    state_replaced: Option<(jukelet_api::node::StateReplaced, ClearReplaced)>,
    /// What the program says of the automatic snapshots it could not take, for `node.overview`.
    snapshots_failed: Option<SnapshotsFailed>,
}

/// What deletes the record of the program that says how it replaced a damaged state database, and nothing else, for
/// `node.clear-state-replaced`: a record that is gone already is no error.
pub type ClearReplaced = Box<dyn FnMut() -> std::io::Result<()>>;

/// The automatic snapshots of a node's state that the program could not take the last time it tried, each kind once,
/// in the order of their kinds: written by whatever takes them, on a thread of its own, and read by the node.
pub type SnapshotsFailed = Arc<std::sync::Mutex<Vec<jukelet_api::node::SnapshotFailed>>>;

impl Node {
    /// Starts a node from a configuration: creates the plugin instances, asks the sources for the items the
    /// screens show, and attaches the devices the plugins report.
    ///
    /// A plugin the program does not have, or one that refuses its settings, stops the start with the reasons.
    /// An item that a source does not have does not: its tile is there and refuses to play, and the log says
    /// why, because a deleted file must not keep the household's jukebox from starting.
    ///
    /// `media` is the address under which the node's server serves local files, such as
    /// `http://127.0.0.1:7878/media`. With it the node has a file server (ADR 0015) and a local file can play
    /// on an output that only fetches HTTP; without it, as in a node that has no server, it cannot.
    ///
    /// A node started this way reads no picture files: a tile whose icon is one shows what stands in for it. See
    /// [`Node::start_in`].
    ///
    /// Its state is kept in memory: it is gone when the node stops. See [`Node::start_keeping`].
    pub fn start(
        config: &Config,
        plugins: &dyn Plugins,
        media: Option<&str>,
    ) -> Result<Self, Vec<String>> {
        Self::start_with(
            None,
            Box::new(MemoryStore::default()),
            None,
            config,
            plugins,
            media,
        )
    }

    /// Starts a node as [`Node::start`] does, for a configuration whose picture files are below `folder`: the
    /// folder that `jukeletd run` reads, or the folder of the one file it reads (ADR 0022, F-TILE-1). The pictures
    /// are read on a thread of their own, and a tile shows what stands in for its picture until it is read.
    pub fn start_in(
        folder: &Path,
        config: &Config,
        plugins: &dyn Plugins,
        media: Option<&str>,
    ) -> Result<Self, Vec<String>> {
        let memory = Box::new(MemoryStore::default());
        Self::start_with(
            Some(folder.to_path_buf()),
            memory,
            None,
            config,
            plugins,
            media,
        )
    }

    /// Starts a node as [`Node::start_in`] does, keeping the core's state in `store` (ADR 0006): what the core kept
    /// before is read from it before any surface shows a screen, and what the core keeps from now on is written to it.
    /// A collection that cannot be read is said in the log, and the node starts without it.
    pub fn start_keeping(
        folder: &Path,
        store: Box<dyn Store>,
        config: &Config,
        plugins: &dyn Plugins,
        media: Option<&str>,
    ) -> Result<Self, Vec<String>> {
        Self::start_with(
            Some(folder.to_path_buf()),
            store,
            None,
            config,
            plugins,
            media,
        )
    }

    /// Starts a node as [`Node::start_keeping`] does, with the persistent cache of what the sources said of their
    /// items (NF-OFF-3): an item whose source cannot say it now is shown as the cache kept it, from the first image
    /// on, and asked for again.
    pub fn start_cached(
        folder: &Path,
        store: Box<dyn Store>,
        cache: Cache,
        config: &Config,
        plugins: &dyn Plugins,
        media: Option<&str>,
    ) -> Result<Self, Vec<String>> {
        let folder = Some(folder.to_path_buf());
        Self::start_with(folder, store, Some(cache), config, plugins, media)
    }

    fn start_with(
        folder: Option<PathBuf>,
        store: Box<dyn Store>,
        cache: Option<Cache>,
        config: &Config,
        plugins: &dyn Plugins,
        media: Option<&str>,
    ) -> Result<Self, Vec<String>> {
        let queue = Queue::default();
        let mut problems = Vec::new();
        let mut log = Vec::new();

        let mut sources = BTreeMap::new();
        for (key, instance) in &config.sources {
            let requests = crate::http::Requests::default();
            let what = format!("source '{key}' (plugin '{}')", instance.plugin);
            match contain::made(Fuse::default(), what, |fuse| {
                plugins.fused_source(key, instance, &requests, fuse)
            }) {
                Ok(plugin) => {
                    let instance =
                        SourceInstance::new(instance.clone(), plugin, requests, cache.clone());
                    sources.insert(key.clone(), instance);
                }
                Err(reason) => problems.push(unavailable("source", key, &instance.plugin, &reason)),
            }
        }
        let mut next_instance = 0;
        let mut outputs = BTreeMap::new();
        for (key, instance) in &config.outputs {
            match new_output(plugins, &queue, &mut next_instance, key, instance) {
                Ok((number, output)) => drop(outputs.insert(number, output)),
                Err(reason) => problems.push(unavailable("output", key, &instance.plugin, &reason)),
            }
        }
        let mut surfaces = BTreeMap::new();
        let all = (config.stations.iter())
            .flat_map(|station| (0..station.surfaces.len()).map(move |index| (station, index)));
        for (station, index) in all {
            let instance = &station.surfaces[index];
            let place = place(&station.surfaces, index);
            let station = &station.key;
            match new_surface(
                plugins,
                &queue,
                &mut next_instance,
                station,
                instance,
                place,
            ) {
                Ok((number, surface)) => drop(surfaces.insert(number, surface)),
                Err(reason) => {
                    problems.push(unavailable("surface", station, &instance.plugin, &reason))
                }
            }
        }
        problems.extend(unnamed_outputs(config));
        let zone = (Zone::named(config.timezone.as_deref()))
            .map_err(|problem| problems.push(problem))
            .ok();
        let Some(zone) = zone.filter(|_| problems.is_empty()) else {
            return Err(problems);
        };

        // Nothing is asked of the sources yet: the items in sight are, once the surfaces show what they show (D230).
        log.extend(unknown_languages(config));

        // Both transformers of ADR 0015 serve what they hand out at the media address.
        let transformers: Vec<Transformer> = (media.iter())
            .flat_map(|_| [Transformer::FileServer, Transformer::StreamProxy])
            .collect();
        let core = Core::new(Setup {
            rules: config.rules.clone(),
            screens: config.screens.clone(),
            stations: station_setups(config),
            profiles: config.profiles.clone(),
            household_profile: config.household_profile.clone(),
            items: Vec::new(),
            transformers: transformers.clone(),
            behaviours: config.behaviours.clone(),
            household_slots: config.household_slots.clone(),
            finished_rule: config.finished_rule,
            gestures: config.gestures,
            series: config.series.clone(),
            collections: config.collections.clone(),
            trees: config.trees.clone(),
            modes: config.modes.clone(),
            scenes: config.scenes.clone(),
            output_accounts: config.output_accounts.clone(),
        });
        let mut node = Self {
            core,
            store,
            identity: None,
            kept_sign_ins: None,
            kept_unread: None,
            pins: mpsc::channel(),
            requests: mpsc::channel(),
            sending: Arc::default(),
            unanswered: 0,
            messages: Messages::new(),
            // Until the program that runs the node gives it a place in its state folder, the sounds are kept in a
            // private temporary folder.
            speech: Speech::new(),
            config_folder: folder.clone(),
            ahead_due: false,
            ahead_asked: 0,
            ahead_wanted: Arc::default(),
            ahead_failed: BTreeSet::new(),
            unreadable_history: BTreeSet::new(),
            keeping: Default::default(),
            unplayable: BTreeMap::new(),
            speaking: BTreeMap::new(),
            asked: 0,
            folding: Default::default(),
            soon: Vec::new(),
            soon_since: Duration::ZERO,
            soon_lost: false,
            checking: false,
            waiting: VecDeque::new(),
            restoring: false,
            refused: BTreeSet::new(),
            unspent: Duration::ZERO,
            clock: None,
            zone,
            running: Duration::ZERO,
            read_clock_in: READ_CLOCK_EVERY,
            placed: placed_in(config),
            said: BTreeMap::new(),
            ask_after: BTreeMap::new(),
            missing: BTreeSet::new(),
            holding: None,
            describing: BTreeMap::new(),
            describing_next: BTreeMap::new(),
            alarms_said: BTreeSet::new(),
            sight: Vec::new(),
            wanted: Vec::new(),
            look_at_the_latest: Duration::ZERO,
            not_in_cache: BTreeSet::new(),
            looks: 0,
            kept_waits: BTreeMap::new(),
            unreached: BTreeSet::new(),
            away: BTreeSet::new(),
            cache,
            from_cache: BTreeSet::new(),
            artwork_urls: BTreeMap::new(),
            wanted_artwork: BTreeSet::new(),
            artwork_refused: BTreeMap::new(),
            probe: None,
            told: Told::default(),
            queue,
            config: config.clone(),
            configuration: None,
            schema: crate::config::schema::typed(&plugins.declared_settings()),
            tracing: None,
            for_assistant: false,
            sources,
            outputs,
            surfaces,
            next_instance,
            next_surface: 1,
            clashing: BTreeSet::new(),
            transformers,
            fonts: FontSet::bundled(),
            theme: Theme::default(),
            renderer: render,
            media_base: media.map(|base| base.trim_end_matches('/').to_owned()),
            find_address: Box::new(this_machine_on_the_network),
            media_secret: api::media_secret(),
            media: HashMap::new(),
            rendered: HashMap::new(),
            pictures: Pictures::new(folder),
            sent: BTreeMap::new(),
            taken: BTreeMap::new(),
            undrawable: BTreeSet::new(),
            refusal: None,
            elsewhere: BTreeMap::new(),
            images: HashMap::new(),
            items: BTreeMap::new(),
            titles: BTreeMap::new(),
            entries_at: BTreeMap::new(),
            listed_for: BTreeMap::new(),
            accounts: BTreeMap::new(),
            accounts_said: BTreeMap::new(),
            redirects: BTreeMap::new(),
            accounts_in: ACCOUNTS_EVERY,
            accounts_now: false,
            accounts_unsaid: BTreeMap::new(),
            sign_ins: sign_ins::SignIns::default(),
            accounts_unknown: BTreeMap::new(),
            refusing: BTreeSet::new(),
            refusing_said: BTreeSet::new(),
            unsigned_items: BTreeSet::new(),
            told_accounts: Vec::new(),
            listing: BTreeMap::new(),
            listing_nodes: BTreeMap::new(),
            browsing: Vec::new(),
            findable: plugins.findable(),
            searches: BTreeMap::new(),
            seen: Vec::new(),
            searching_nodes: BTreeMap::new(),
            further: BTreeMap::new(),
            renewing: BTreeMap::new(),
            ahead: BTreeSet::new(),
            listing_series: BTreeMap::new(),
            marks: marks::Marks::default(),
            listing_artists: BTreeMap::new(),
            screens: BTreeMap::new(),
            playing: BTreeMap::new(),
            restarts: BTreeMap::new(),
            left_playing: BTreeMap::new(),
            shutting_down: false,
            token_uses: users::TokenUses::new(),
            published: BTreeMap::new(),
            published_profiles: BTreeMap::new(),
            published_volumes: BTreeMap::new(),
            published_modes: BTreeMap::new(),
            streams: BTreeMap::new(),
            changes: Vec::new(),
            integrations: BTreeMap::new(),
            handed: 0,
            unhanded: Vec::new(),
            reported: Vec::new(),
            shown_to_integrations: Vec::new(),
            integrating: false,
            events: Vec::new(),
            log: Log::of(log),
            detailed: false,
            heard: BTreeMap::new(),
            foreign_said: BTreeMap::new(),
            replaced_rules: Default::default(),
            users: crate::users::Users::in_memory(),
            setup: users::Setup::default(),
            console: Vec::new(),
            state_replaced: None,
            snapshots_failed: None,
        };
        node.pictures.use_only(named::in_config(config));
        if let Some(cache) = node.cache.clone() {
            node.pictures.use_cache(cache);
        }
        // Who the node is, before the core makes an identifier, and what the core kept before, before anything shows or
        // plays.
        node.identify();
        // A history recorded before profiles were named is named before the core reads the names.
        node.name_histories();
        node.read_last_trim();
        node.restore(jukelet_core::RESTORED);
        // What a deletion owes is purged before anything plays.
        node.purge_at_start();
        // The totals of the histories go on from where the last fold kept them, before anything plays.
        node.fold_histories();
        // And the waits services asked for, before any source is asked.
        node.restore_waits();
        // The items whose sources could not reach them are offline from the first image on (found by the review of A2).
        node.connect();
        // And those of an account that is not signed in say so from the first image on.
        node.read_accounts();
        for output in node.outputs.keys().copied().collect::<Vec<_>>() {
            node.refresh_output(output);
        }
        // The surfaces come, and the items they show, and those the rules play, are described from the cache or by
        // their sources before anything is drawn (D230).
        node.holding = Some(BTreeMap::new());
        for surface in node.surfaces.keys().copied().collect::<Vec<_>>() {
            node.refresh_surface(surface);
        }
        node.pump();
        node.look();
        for (surface, (screen, page, pages, tiles)) in node.holding.take().unwrap_or_default() {
            node.show_tiles(surface, screen, page, pages, tiles);
        }
        node.connect();
        // What the sources said of their sign-ins while they were asked.
        node.read_accounts();
        // Not at the start's own pump, but at the next, so that a program that gives the node the folder of its
        // sounds right after the start has them made there, not in a temporary folder.
        node.ahead_due = true;
        // An integration whose settings name a secret waits for the identity data, which the program gives next.
        node.integrate_quietly(plugins, true);
        Ok(node)
    }

    /// The configuration the node runs.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Gives the node the connectivity service (ADR 0018), which it asks as time goes by; a node without one takes the
    /// internet for there. The probe is told the hosts of the items that need the internet, and what it found is
    /// handed to the core at once.
    pub fn use_probe(&mut self, probe: Box<dyn Probe>) {
        // Sources that could not reach their service before the probe came are a reason to look soon.
        if !self.away.is_empty() {
            probe.ask();
        }
        self.probe = Some(probe);
        self.aim_probe();
        self.connect();
    }

    /// Tells the probe the hosts of the items that need the internet, as they are described now.
    fn aim_probe(&self) {
        let Some(probe) = &self.probe else {
            return;
        };
        let hosts: BTreeSet<Host> = (self.items.values())
            .flat_map(|item| &item.forms)
            .filter(|form| form.needs_internet())
            .filter_map(|form| match form {
                Form::HttpStream { url, .. } => Host::of(url),
                _ => None,
            })
            .collect();
        probe.aim(hosts.into_iter().collect());
    }

    /// Hands the core what is known of the connections when it changed (ADR 0018): whether the internet answers, by
    /// the probe, and the items whose sources said they could not reach them. The log says when the local network or
    /// the internet goes and comes back. When the internet comes back, the items not reached are asked for at once
    /// (NF-OFF-5).
    fn connect(&mut self) {
        let reach = (self.probe.as_ref()).and_then(|probe| probe.reach());
        let internet = reach.is_none_or(|reach| reach.internet);
        let local = reach.is_none_or(|reach| reach.local);
        if local != self.told.local {
            self.log.push(match local {
                false => "the node has no network: only what is on this machine plays".to_owned(),
                true => "the node has a network again".to_owned(),
            });
        }
        // That the internet is away is said while the node has a network, and that it is back only after that was said
        // (found by the review of A2).
        let said_away = match local {
            true => !internet,
            false => self.told.said_away,
        };
        if said_away != self.told.said_away {
            self.log.push(match said_away {
                true => "the internet cannot be reached: the tiles that need it are offline until it is back"
                    .to_owned(),
                false => "the internet is back: the tiles that need it play again".to_owned(),
            });
        }
        // The sources are asked before the core is told, so that it gets what they say now (found by the review of A2).
        if internet
            && local
            && !(self.told.internet && self.told.local)
            && !self.unreached.is_empty()
        {
            self.ask_unreached_now();
        }
        // The artwork that could not be had while they were away is asked for again at once, not after its wait
        // (found by the review of A3's artwork).
        if (internet && !self.told.internet) || (local && !self.told.local) {
            self.pictures.renew_failed();
        }
        // A source that says it cannot reach its service may be the first to see the network go.
        if let Some(probe) = &self.probe
            && self.away.difference(&self.told.away).next().is_some()
        {
            probe.ask();
        }
        let told = Told {
            local,
            internet,
            said_away,
            away: self.away.clone(),
        };
        if told == self.told {
            return;
        }
        self.told = told;
        self.step(Input::Connectivity {
            network: local,
            internet,
            unreached: self.away.iter().copied().collect(),
        });
    }

    /// Gives the node a view of the sign-ins the program keeps, so that `account.notices` lists those nothing
    /// uses and `account.sign-out` removes one (D181). Without it the node knows the sign-ins of the accounts its
    /// sources name only.
    pub fn use_kept_sign_ins(&mut self, kept: Box<dyn KeptSignIns>) {
        self.kept_sign_ins = Some(Box::new(contain::Guarded(kept)));
    }

    /// Gives the node the PINs of the profiles, which it checks when a device switches to a profile with one
    /// (F-PRF-4, D26). A profile that asks for a PIN and has none is said in the log: a device cannot switch to it.
    /// Without identity data, as without a state folder, no PIN is right.
    pub fn use_identity(&mut self, identity: Identity) {
        self.identity = Some(Arc::new(identity));
        self.say_missing_pins();
    }

    /// Says in the log each profile of the station that asks for a PIN and has none: when the node gets its PINs,
    /// and again after a change of the configuration (found by the review of A3).
    fn say_missing_pins(&mut self) {
        let Some(identity) = &self.identity else {
            return;
        };
        let mut said = BTreeSet::new();
        let profiles = (self.config.stations.iter())
            .filter_map(|station| self.core.profiles(&station.key))
            .flat_map(|profiles| profiles.selectable());
        for profile in profiles {
            let key = profile.key.to_string();
            if profile.pin && !identity.has_pin(&key) && said.insert(key.clone()) {
                self.log.push(format!(
                    "the profile '{key}' asks for a PIN and has none: a device cannot switch to it until one is set \
                     with `jukeletd pin {key} --state <folder>` and the node is started again"
                ));
            }
        }
    }

    /// Sends the configuration's HTTP request `request` that the rule `rule`, or a press, asked for on `station`
    /// (F-ACT-4, D126), on a thread of its own, with the secrets it names, at most [`SENDING_AT_ONCE`] at a time; the
    /// answer is given to the core as it comes. A request that cannot be sent is answered at once: a secret that is not set, a URL that is a
    /// secret and not one a request may have, or too many on their way. The reason never holds a secret.
    fn send_request(
        &mut self,
        rule: Option<ConfigKey>,
        station: ConfigKey,
        request: ConfigKey,
    ) -> Option<Input> {
        let failed = |reason: String| {
            Some(Input::RequestDone {
                rule: rule.clone(),
                station: station.clone(),
                request: request.clone(),
                outcome: RequestOutcome::Failed { reason },
            })
        };
        let Some(written) = self.config.requests.get(&request) else {
            return failed("the configuration has no such request any more".into());
        };
        let secret_url = matches!(written.url, jukelet_core::request::Value::Secret(_));
        let (outgoing, secrets) = match fill_in(written, self.identity.as_deref()) {
            Ok(filled) => filled,
            Err(reason) => return failed(reason),
        };
        let sending = self.sending.clone();
        if sending.fetch_add(1, std::sync::atomic::Ordering::AcqRel) >= SENDING_AT_ONCE {
            sending.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            return failed(format!(
                "{SENDING_AT_ONCE} requests were on their way and had not been answered"
            ));
        }
        let sender = self.requests.0.clone();
        let done = {
            let (rule, station, request) = (rule.clone(), station.clone(), request.clone());
            move |outcome| Input::RequestDone {
                rule,
                station,
                request,
                outcome,
            }
        };
        let started = std::thread::Builder::new()
            .name("jukelet-request".into())
            .spawn(move || {
                let outcome = match http::send(&outgoing) {
                    Ok(status) => RequestOutcome::Answered { status },
                    // The client may say a URL in a form of its own, or only its host or path; a URL that is a
                    // secret is left out by saying only the kind of failure.
                    Err(failed) => RequestOutcome::Failed {
                        reason: match secret_url {
                            true => failed.kind,
                            false => redacted(failed.said, &secrets),
                        },
                    },
                };
                sending.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                let _ = sender.send(done(outcome));
            });
        match started {
            Ok(_) => {
                self.unanswered += 1;
                None
            }
            Err(error) => {
                self.sending
                    .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                failed(format!("no thread could be started to send it: {error}"))
            }
        }
    }

    /// An incoming webhook was called with `token` (F-ACT-4, D45): the rules of the webhook it names fire. Says whether
    /// the token is one of a webhook; without identity data, as without a state folder, none is.
    pub fn call_webhook(&mut self, token: &str) -> bool {
        let hook = (self.identity.as_deref())
            .and_then(|identity| identity.webhook_of(token))
            .and_then(|name| name.parse::<Slug>().ok());
        let Some(hook) = hook else {
            return false;
        };
        self.step(Input::WebhookCalled { hook });
        self.pump();
        true
    }

    /// Says `message` on the output of `station`, in the language and the voice of its active profile (F-ACT-11): the
    /// sound is made by the voice's engine, or taken from the sounds made before, and announced on the output as
    /// `kind` with `priority`, if the output is free within `within`. The time the sound takes to be made or found
    /// counts against `within`, so a `within` of zero is too short for anything to be said. What came of it is said in
    /// the events and, when it was not spoken, in the log; `surface` is the one whose press asked for it.
    pub fn say(
        &mut self,
        station: ConfigKey,
        message: Message,
        kind: String,
        priority: u8,
        within: Duration,
        surface: Option<SurfaceId>,
    ) {
        self.step(Input::Say {
            station,
            message,
            kind,
            priority,
            within_ms: u64::try_from(within.as_millis()).unwrap_or(u64::MAX),
            surface,
        });
        self.pump();
    }

    /// Tells the node that the program replaced its state database at a start, as SQLite's check found it damaged
    /// (ADR 0006), so that `node.overview` says so to whoever looks after the node, until `node.clear-state-replaced`
    /// asks the node to `clear` the program's record of it.
    pub fn say_state_replaced(
        &mut self,
        replaced: jukelet_api::node::StateReplaced,
        clear: ClearReplaced,
    ) {
        self.state_replaced = Some((replaced, clear));
    }

    /// Gives the node what the program says of the automatic snapshots of its state that it could not take, so that
    /// `node.overview` says it, as it is when someone asks.
    pub fn watch_snapshots(&mut self, failed: SnapshotsFailed) {
        self.snapshots_failed = Some(failed);
    }

    /// Keeps the sounds of what the node says in `folder`, the node's state folder's own, so that what was said once is
    /// said again without its engine, also after a restart.
    pub fn use_speech_folder(&mut self, folder: PathBuf) {
        self.speech.keep_in(folder);
        self.ahead_due = true;
    }

    /// Asks for the sounds of the texts the node says without values ahead of time (ADR 0021, NF-OFF-1): of each of
    /// the core's messages without values and of the words the rules' feedback says, in the language and the voice of
    /// each profile of a station, unless the text has a recording that can be played. Those asked for before and not
    /// made yet are no longer wanted. A recording that cannot be played is said in the log when it is new.
    fn make_ahead(&mut self) {
        self.ahead_due = false;
        self.ahead_wanted
            .store(false, std::sync::atomic::Ordering::Release);
        self.ahead_wanted = Arc::new(std::sync::atomic::AtomicBool::new(true));
        self.ahead_asked += 1;
        self.ahead_failed.clear();
        // Said in the log when it is new, not again at each batch.
        let unplayable: BTreeMap<_, _> = (self.config.recordings.iter())
            .filter_map(|(key, recording)| {
                let reason = self.recording(&recording.file).err()?;
                Some((
                    key.clone(),
                    format!("'{}', cannot be played: {reason}", recording.file),
                ))
            })
            .collect();
        for ((language, text), why) in &unplayable {
            if self.unplayable.get(&(*language, text.clone())) != Some(why) {
                self.log
                    .push(format!("the recording of '{text}' in '{language}', {why}"));
            }
        }
        self.unplayable = unplayable;
        let Ok(messages) = &self.messages else {
            return;
        };
        let profiles = (self.config.stations.iter())
            .flat_map(|station| {
                (station.profiles.selectable().iter()).map(move |profile| (station, profile))
            })
            .filter_map(|(station, profile)| {
                let voice = profile.voice.as_ref()?;
                let voice = self.config.voices.get(voice)?;
                Some((
                    station,
                    profile,
                    voice,
                    Language::of(profile.language.as_deref()),
                ))
            });
        let mut jobs: Vec<Job<Sound>> = Vec::new();
        for (station, profile, voice, language) in profiles {
            let fixed = crate::messages::keys(language).unwrap_or_default();
            let fixed = (fixed.into_iter())
                .filter(|(_, values)| values.is_empty())
                .map(|(key, _)| Message::new(key));
            // So are the household's words that its rules say when they refuse a press (F-RULE-5), to the profiles they
            // may bind: a rule of an output binds whatever plays there.
            let words = (self.config.rules.iter())
                .filter(|rule| match &rule.scope {
                    jukelet_core::rules::Scope::Profile(key) => *key == profile.key,
                    jukelet_core::rules::Scope::Station(key) => *key == station.key,
                    jukelet_core::rules::Scope::Household
                    | jukelet_core::rules::Scope::Output(_) => true,
                })
                .flat_map(|rule| rule.restrictions.iter())
                .filter_map(|restriction| restriction.feedback.say.get(&language))
                .map(|words| {
                    Message::new(jukelet_core::message::HOUSEHOLD_WORDS)
                        .with("words", jukelet_core::message::Value::Text(words.clone()))
                });
            let texts = (fixed.chain(words))
                .filter_map(|message| messages.format(language, &message).ok())
                // A text whose recording cannot be played is said by the voice, so its sound is made as well.
                .filter(|text| {
                    let recorded = (language, text.trim().to_owned());
                    !self.config.recordings.contains_key(&recorded)
                        || self.unplayable.contains_key(&recorded)
                });
            for text in texts {
                let known = jobs
                    .iter()
                    .any(|job| job.voice == *voice && job.language == language && job.text == text);
                if !known {
                    jobs.push(Job {
                        voice: voice.clone(),
                        language,
                        text,
                        then: Sound::Ahead(self.ahead_asked),
                        wanted: self.ahead_wanted.clone(),
                    });
                }
            }
        }
        self.speech.ahead(jobs);
    }

    /// The path of a recording's file, below the folder of the configuration; or why it cannot be played.
    fn recording(&self, file: &str) -> Result<PathBuf, String> {
        let Some(folder) = &self.config_folder else {
            return Err(
                "this node plays no files of its configuration: it was started without its folder"
                    .into(),
            );
        };
        crate::speech::recording(folder, file)
    }

    /// Asks for the sound of `message` in `language`, for an announcement as `said` says it: the recording of its text,
    /// or the sound of the voice `voice`; or answers at once why it cannot be made. A recording that cannot be played
    /// is said in the log, and the voice speaks instead.
    fn speak(
        &mut self,
        said: Said,
        message: &Message,
        language: Language,
        voice: Option<&ConfigKey>,
    ) -> Option<Input> {
        let text = (self.messages.as_ref())
            .map_err(|reason| format!("the core's messages cannot be read: {reason}"))
            .and_then(|messages| messages.format(language, message));
        // A newer one of its kind takes the place of an older one, also when it fails at once: the older is not made if
        // its turn has not come, and not announced if it has.
        let at = (said.output.clone(), said.kind.clone());
        if let Some((_, older)) = self.speaking.remove(&at) {
            older.store(false, std::sync::atomic::Ordering::Release);
        }
        let text = match text {
            Ok(text) => text,
            Err(reason) => return Some(not_said(said, Unspoken::NotMade(reason))),
        };
        let recorded = (language, text.trim().to_owned());
        if let Some(recording) = self.config.recordings.get(&recorded) {
            match self.recording(&recording.file) {
                Ok(path) => {
                    let form = Form::LocalFile {
                        path: path.to_string_lossy().into_owned(),
                        encoding: recording.encoding.clone(),
                    };
                    return Some(announced(said, form, text, 0));
                }
                Err(reason) => self.log.push(format!(
                    "the recording of '{text}' in '{language}', '{}', cannot be played: {reason}",
                    recording.file
                )),
            }
        }
        let Some(voice) = voice else {
            return Some(not_said(said, Unspoken::NoVoice));
        };
        let Some(voice) = self.config.voices.get(voice).cloned() else {
            let reason = format!("the configuration has no voice '{voice}' any more");
            return Some(not_said(said, Unspoken::NotMade(reason)));
        };
        self.asked += 1;
        let mut said = said;
        said.number = self.asked;
        let wanted = Arc::new(std::sync::atomic::AtomicBool::new(true));
        self.speaking.insert(at, (said.number, wanted.clone()));
        self.speech.ask(Job {
            voice,
            language,
            text: text.clone(),
            then: Sound::Said(said, text),
            wanted,
        });
        None
    }

    /// Announces the sounds the engines made, and gives the core the reason of those they could not make.
    fn take_speech(&mut self) {
        for made in self.speech.take() {
            self.spoken(made);
        }
    }

    fn spoken(&mut self, made: Made<Sound>) {
        let (said, title) = match made.then {
            Sound::Said(said, title) => (said, title),
            // Why a sound made ahead for the configuration as it is could not be made is worth a line; it is made
            // again when it is said.
            Sound::Ahead(asked) => {
                // Each reason once in a batch: a broken engine fails every sound of it the same way.
                if let (Err(reason), false, true) =
                    (made.result, made.skipped, asked == self.ahead_asked)
                    && self.ahead_failed.insert(reason.clone())
                {
                    self.log.push(format!(
                        "a sound made ahead of time cannot be made: {reason}"
                    ));
                }
                return;
            }
        };
        let at = (said.output.clone(), said.kind.clone());
        // The time its sound took is time it waited.
        let waited = u64::try_from(said.asked.elapsed().as_millis()).unwrap_or(u64::MAX);
        let newest = self.speaking.get(&at).map(|(number, _)| *number) == Some(said.number);
        let result = match made.result {
            // A newer one of its kind was asked for while this one was made: that one is said instead. Why an engine
            // failed is still worth a line.
            Err(reason) if !newest && !made.skipped => {
                self.log.push(format!(
                    "a sound for the output '{}' that a newer one replaced cannot be made: {reason}",
                    said.output
                ));
                Err(Unspoken::Replaced)
            }
            _ if !newest => Err(Unspoken::Replaced),
            Ok(_) if waited > said.within_ms => Err(Unspoken::TooLate),
            Ok(path) => Ok(path),
            Err(reason) => Err(Unspoken::NotMade(reason)),
        };
        if newest {
            self.speaking.remove(&at);
        }
        let input = match result {
            Ok(path) => {
                let form = Form::LocalFile {
                    path: path.to_string_lossy().into_owned(),
                    encoding: Encoding {
                        container: "wav".parse().ok(),
                        codec: "pcm".parse().ok(),
                    },
                };
                announced(said, form, title, waited)
            }
            Err(reason) => not_said(said, reason),
        };
        self.step(input);
    }

    /// Finds this machine's address on its local network with `find`, each time a file is handed out by a server of
    /// every interface, in place of asking the machine. For tests only, with the feature `test-support`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn find_address_with(&mut self, find: impl Fn() -> Option<std::net::IpAddr> + 'static) {
        self.find_address = Box::new(find);
    }

    /// Waits until the engines have made every sound asked for, at most `timeout`, and announces them. For tests only,
    /// with the feature `test-support`: it blocks the node's thread.
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_speech(&mut self, timeout: Duration) {
        for made in self.speech.wait(timeout) {
            self.spoken(made);
        }
        self.pump();
    }

    /// How many entries of sources' trees the node keeps where they are, their titles and pictures for: those its
    /// surfaces listed. For tests only, with the feature `test-support`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn entries_known(&self) -> usize {
        self.entries_at.len()
    }

    /// Gives the core the answers of the HTTP requests that came.
    fn take_requests(&mut self) {
        while let Ok(answer) = self.requests.1.try_recv() {
            self.unanswered = self.unanswered.saturating_sub(1);
            self.step(answer);
        }
    }

    /// Waits until the HTTP requests on their way have been answered, at most `timeout`, and gives the core their
    /// answers. For tests only, with the feature `test-support`: it blocks the node's thread.
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_requests(&mut self, timeout: Duration) {
        let until = web_time::Instant::now() + timeout;
        while self.unanswered > 0 {
            let left = until.saturating_duration_since(web_time::Instant::now());
            match self.requests.1.recv_timeout(left) {
                Ok(answer) => {
                    self.unanswered -= 1;
                    self.step(answer);
                }
                Err(_) => return,
            }
        }
    }

    /// Gives the core the answers of the PIN checks that came.
    fn take_pin_checks(&mut self) {
        while let Ok(answer) = self.pins.1.try_recv() {
            self.pin_checked(answer);
        }
    }

    /// Gives the core the answer of the check that ran, and starts the next that waits and that the core still waits
    /// for: each station enters one PIN at a time, and one whose digits were left asks no more (found by the review of
    /// A5).
    fn pin_checked(&mut self, answer: Input) {
        self.checking = false;
        self.step(answer);
        while !self.checking
            && let Some(job) = self.waiting.pop_front()
        {
            if !self.core.awaits_pin(job.check) {
                continue;
            }
            if let Some(answer) = self.start_check(job) {
                self.step(answer);
            }
        }
    }

    /// Waits until the PIN checks that run have answered, at most `timeout`, and gives the core their answers. For
    /// tests only, with the feature `test-support`: it blocks the node's thread.
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_pins(&mut self, timeout: Duration) {
        let until = web_time::Instant::now() + timeout;
        while self.checking {
            let left = until.saturating_duration_since(web_time::Instant::now());
            match self.pins.1.recv_timeout(left) {
                Ok(answer) => self.pin_checked(answer),
                Err(_) => return,
            }
        }
    }

    /// Gives the node what changes its configuration through the API. Without it the node refuses such
    /// changes: it has nowhere to keep them.
    pub fn set_configuration(&mut self, configuration: Box<dyn Configuration>) {
        self.configuration = Some(configuration);
    }

    /// What a change of the configuration is refused for, and what is only said of it, when its rules of the clock
    /// would play an item whose source, as far as the node knows it now, does not let it play by itself at a set time
    /// (`no-alarm`, ADR 0015, D204). Such a rule is refused when it is saved: when it is new or changed against what
    /// the node runs and what the last change replaced, so that going back to that can never be refused. A rule the
    /// node ran so is refused each time it fires, and the log says so here. An item the node knows nothing of yet is
    /// refused when such a rule fires.
    fn alarms(&self, config: &Config) -> (Vec<String>, Vec<String>) {
        let ran = |rule: &ConfigKey| {
            let new = (config.rules.iter()).find(|known| known.key == *rule);
            let same =
                |rules: &jukelet_core::rules::Rules| (rules.iter()).any(|known| Some(known) == new);
            same(&self.config.rules) || same(&self.replaced_rules)
        };
        let (kept, saved): (Vec<_>, Vec<_>) = (alarms(&self.core, config, &placed_in(config))
            .into_iter())
        .partition(|(rule, _)| ran(rule));
        let refused = (saved.into_iter())
            .map(|(rule, what)| {
                format!(
                    "rule '{rule}': it would play {what} at a set time, which its source does not allow (no-alarm)"
                )
            })
            .collect();
        let said = (kept.iter())
            .map(|(rule, what)| alarm_said(rule, what))
            .collect();
        (refused, said)
    }

    /// Applies a changed configuration without a restart, as a whole or not at all (ADR 0005, S-25). `Ok`
    /// says whether anything changed.
    ///
    /// What the plugins reported before the change is handled first, against the node as it was. Plugin
    /// instances that the new configuration says the same of are kept, with their devices and with what
    /// plays on them, and the items of a kept source are not asked for again. Everything a new or changed
    /// instance needs is created first; if a plugin is not available or refuses its settings, the reasons are
    /// returned and the node runs on as it was. After that nothing can fail: instances that are gone are
    /// taken away, an output of theirs that plays is told to stop and a surface of theirs is cleared, the
    /// core is given the new setup, and the new instances attach their devices. As at the start, an item that
    /// a source does not have is no reason to refuse: its tile refuses to play and the log says why. It is
    /// asked for again at the next change and with every item every [`DESCRIBE_EVERY`]; one whose source could not
    /// be reached, or did not answer yet, is asked for again a moment later and then every [`DESCRIBE_AGAIN`].
    ///
    /// A changed instance is created while the one it replaces still exists, so a plugin that holds a device
    /// only one instance can hold refuses the change. An instance that was created for a change which is
    /// then refused is dropped again.
    /// Lets go of what is being listed of the sources `replaced`, whose plugins were made again: the pages' cursors are
    /// the old plugin's. A search of such a node begins again, of the new plugin, as the core still waits for it.
    fn forget_lists_of(&mut self, replaced: &BTreeSet<ConfigKey>) {
        let from_replaced =
            |pending: &PendingNode| (pending.from.iter()).any(|at| replaced.contains(&at.source));
        self.listing_nodes
            .retain(|_, (pending, _)| !from_replaced(pending));
        for (pending, _) in self.searching_nodes.values_mut() {
            if (pending.from.iter()).any(|at| replaced.contains(&at.source)) {
                let (node, from) = (pending.node.clone(), pending.from.clone());
                let accounts = pending.accounts.clone();
                *pending = PendingSearch::new(node, from, accounts, pending.prefixes.clone());
            }
        }
        self.renewing
            .retain(|_, (pending, _)| !from_replaced(pending));
        self.further
            .retain(|_, further| !from_replaced(&further.pending));
        self.forget_browsing(from_replaced);
        for source in replaced {
            self.forget_seen(source, |_| true);
        }
    }

    pub fn apply(&mut self, config: &Config, plugins: &dyn Plugins) -> Result<bool, Vec<String>> {
        // The program's plugins are the same for every configuration; a program may still say them anew.
        self.findable = plugins.findable();
        // A change a caller asked for is written to the audit trail before the node first runs it, and is not made
        // when the trail cannot have it: a privileged change is never made without a trace (ADR 0023).
        if let Some(mut tracing) = self.tracing.take() {
            // A token's change does not have a key send a request that no key sent: the node would send it at the
            // token's press, though no person put it on a key. Asked of the change itself, the first time the node is
            // asked to apply it, and not of the way back to what the node ran.
            if tracing.written.is_none()
                && tracing.caller.token().is_some()
                && !tracing.caller.confirmed()
            {
                let sent = self.config.requests_on_keys();
                let added =
                    (config.requests_on_keys().into_iter()).find(|request| !sent.contains(request));
                if let Some(request) = added {
                    let refused = crate::permissions::token_cannot_give_a_key(&request);
                    let reasons = vec![refused.message.clone()];
                    tracing.refused = Some(refused);
                    self.tracing = Some(tracing);
                    return Err(reasons);
                }
            }
            if tracing.written.is_none() {
                tracing.written = Some(self.audit(&tracing.caller, tracing.what.clone()));
            }
            let untraced = tracing.written == Some(None);
            self.tracing = Some(tracing);
            if untraced {
                return Err(vec!["the audit trail cannot record the change".into()]);
            }
        }
        if *config == self.config {
            return Ok(false);
        }
        // What the devices reported so far was meant for the node as it is: a press on a key is a press on
        // what the key showed.
        self.pump();
        let mut problems = Vec::new();
        let mut next = self.next_instance;
        let zone = (Zone::named(config.timezone.as_deref()))
            .map_err(|problem| problems.push(problem))
            .ok();

        let mut new_sources = BTreeMap::new();
        for (key, instance) in &config.sources {
            if (self.sources.get(key)).is_some_and(|source| same_plugin(&source.instance, instance))
            {
                continue;
            }
            let requests = crate::http::Requests::default();
            let what = format!("source '{key}' (plugin '{}')", instance.plugin);
            match contain::made(Fuse::default(), what, |fuse| {
                plugins.fused_source(key, instance, &requests, fuse)
            }) {
                Ok(plugin) => {
                    let mut made =
                        SourceInstance::new(instance.clone(), plugin, requests, self.cache.clone());
                    // The service's wait is of the service, which a change of the source's settings does not
                    // change: the same plugin under the same key goes on waiting.
                    if let Some(before) = (self.sources.get(key))
                        .filter(|before| before.instance.plugin == instance.plugin)
                    {
                        made.plugin.wait = before.plugin.wait;
                    }
                    new_sources.insert(key.clone(), made);
                }
                Err(reason) => problems.push(unavailable("source", key, &instance.plugin, &reason)),
            }
        }
        let mut new_outputs = Vec::new();
        for (key, instance) in &config.outputs {
            let same = |output: &OutputInstance| output.key == *key && output.instance == *instance;
            if self.outputs.values().any(same) {
                continue;
            }
            match new_output(plugins, &self.queue, &mut next, key, instance) {
                Ok(output) => new_outputs.push(output),
                Err(reason) => problems.push(unavailable("output", key, &instance.plugin, &reason)),
            }
        }
        // Surfaces have no keys: one that the configuration says the same of as before is the same one. Each station
        // keeps its own first; one that is left over goes to a station that has a surface like it and no instance of
        // it, as a renamed station does: a device that a plugin instance holds is not opened twice (found by the
        // review of A5).
        let mut gone_surfaces: Vec<usize> = self.surfaces.keys().copied().collect();
        let mut moved = Vec::new();
        let mut new_surfaces = Vec::new();
        let all: Vec<(&Station, usize)> = (config.stations.iter())
            .flat_map(|station| (0..station.surfaces.len()).map(move |index| (station, index)))
            .collect();
        let mut unkept = Vec::new();
        for (here, pass) in [(true, all), (false, Vec::new())] {
            let pass = if here {
                pass
            } else {
                std::mem::take(&mut unkept)
            };
            for (station, index) in pass {
                let instance = &station.surfaces[index];
                let kept = gone_surfaces.iter().position(|number| {
                    let surface = &self.surfaces[number];
                    surface.instance == *instance && (!here || surface.station == station.key)
                });
                match kept {
                    // Its place is the one it has among the station's surfaces now, as one made here would have.
                    Some(kept) => moved.push((
                        gone_surfaces.remove(kept),
                        station.key.clone(),
                        place(&station.surfaces, index),
                    )),
                    None if here => unkept.push((station, index)),
                    None => {
                        let place = place(&station.surfaces, index);
                        let station = &station.key;
                        match new_surface(plugins, &self.queue, &mut next, station, instance, place)
                        {
                            Ok(surface) => new_surfaces.push(surface),
                            Err(reason) => problems.push(unavailable(
                                "surface",
                                station,
                                &instance.plugin,
                                &reason,
                            )),
                        }
                    }
                }
            }
        }
        problems.extend(unnamed_outputs(config));
        let (refused, alarms_said) = self.alarms(config);
        problems.extend(refused);
        // Numbers are not used again, also not those of instances that are dropped here.
        self.next_instance = next;
        if !problems.is_empty() {
            return Err(problems);
        }

        // From here on the change happens.
        let leaving: Vec<ConfigKey> = (self.sources.iter())
            .filter(|(key, source)| {
                !(config.sources.get(*key))
                    .is_some_and(|instance| same_plugin(&source.instance, instance))
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in leaving {
            if let Some(mut source) = self.sources.remove(&key) {
                let what = format!("source '{key}' (plugin '{}')", source.instance.plugin);
                self.let_go_of(&what, &mut source.plugin.inner);
            }
        }
        for (key, source) in &mut self.sources {
            if let Some(instance) = config.sources.get(key) {
                source.budget.set_rate(instance.requests_per_second);
                source.instance = instance.clone();
            }
        }
        // Items of a source that is as it was are not asked for again: a source that does not answer just
        // now must not take away tiles that work, and a change costs no more than what it changes.
        let placed = placed_in(config);
        let keep = |id: &ItemId| {
            (placed.get(id).and_then(|at| config.items.get(*at)))
                .is_some_and(|item| !new_sources.contains_key(&item.source))
        };
        self.items.retain(|id, _| keep(id));
        self.said.retain(|id, _| keep(id));
        // What a source could not say, or does not have, is asked for again at a change, once it is in sight.
        self.ask_after.clear();
        // What a source said it does not have is asked as anew, and said again.
        self.missing.clear();
        // The cache is read again for what it had nothing of, as a source made again may have had it kept.
        self.not_in_cache.clear();
        self.unreached.retain(keep);
        self.away.retain(keep);
        self.from_cache.retain(keep);
        self.forget_lists_of(&new_sources.keys().cloned().collect());
        let replaced: Vec<ConfigKey> = new_sources.keys().cloned().collect();
        self.sources.append(&mut new_sources);
        // Which accounts are signed in is asked of the plugins as they are now, for the accounts the new
        // configuration names; what changed is said and told to the core below, once it has the configuration.
        // What the configuration does not name any more waits for nothing.
        (self.unsigned_items).retain(|id| placed.contains_key(id));
        if config.stations != self.config.stations {
            (self.log).extend(unknown_languages(config));
        }
        // An item the configuration no longer has, and no list shows, needs no address.
        let entries_at = &self.entries_at;
        let still = |item: &ItemId| placed.contains_key(item) || entries_at.contains_key(item);
        (self.artwork_urls).retain(|item, _| still(item));
        (self.artwork_refused).retain(|item, _| still(item));
        self.placed = placed;
        // The core is given what the node knows of the items; the items in sight are asked for once it shows them.
        let items: Vec<Item> = self.items.values().cloned().collect();

        let gone_outputs: Vec<usize> = (self.outputs.iter())
            .filter(|(_, output)| config.outputs.get(&output.key) != Some(&output.instance))
            .map(|(number, _)| *number)
            .collect();
        for number in gone_outputs {
            let Some(mut output) = self.outputs.remove(&number) else {
                continue;
            };
            for (device, key) in std::mem::take(&mut output.devices) {
                // Only what Jukelet started is stopped; what the device plays of its own is not ours.
                if matches!(self.playing.get(&key), Some(Some(_)))
                    && let Err(error) = output.plugin.stop(device)
                {
                    self.log
                        .push(format!("the output '{key}' refused to stop: {error:?}"));
                }
                self.step(Input::OutputDetached { output: key });
            }
            let what = format!(
                "output '{}' (plugin '{}')",
                output.key, output.instance.plugin
            );
            self.let_go_of(&what, &mut output.plugin);
        }
        for number in gone_surfaces {
            let Some(mut surface) = self.surfaces.remove(&number) else {
                continue;
            };
            for (device, (id, _)) in std::mem::take(&mut surface.devices) {
                // A surface that is no longer the node's does not keep showing the node's tiles.
                if let Err(error) = surface.plugin.clear(device.clone()) {
                    self.log
                        .push(format!("the surface '{device}' was not cleared: {error:?}"));
                }
                self.forget(id);
                self.step(Input::SurfaceDetached { surface: id });
            }
            let what = format!(
                "surface '{}' of station '{}' (plugin '{}')",
                surface.place, surface.station, surface.instance.plugin
            );
            self.let_go_of(&what, &mut surface.plugin);
        }

        // A surface that is on another station, or at another place, now is attached again under what it is now.
        let mut placed = Vec::new();
        for (number, station, place) in moved {
            if let Some(surface) = self.surfaces.get_mut(&number)
                && (surface.station != station || surface.place != place)
            {
                surface.station = station;
                surface.place = place;
                placed.push(number);
            }
        }
        // What a station's surfaces are drawn with and how they are sent, by station: a station renamed or added with
        // another edge or shift counts as much as one whose edge or shift changed (found by the review of A5).
        let edges = |config: &Config| -> Vec<(ConfigKey, u8)> {
            (config.stations.iter())
                .map(|station| (station.key.clone(), station.hidden_edge))
                .collect()
        };
        let shifts = |config: &Config| -> Vec<(ConfigKey, Shift)> {
            (config.stations.iter())
                .map(|station| (station.key.clone(), station.shift))
                .collect()
        };
        let hidden = edges(&self.config) != edges(config);
        // The shift changes what the devices are sent, and where a picture shown as given is drawn on its tile.
        let shifted = shifts(&self.config) != shifts(config);
        let sent_elsewhere = hidden || shifted || !placed.is_empty();
        let before = std::mem::replace(&mut self.config, config.clone());
        self.replaced_rules = before.rules;
        self.log.extend(alarms_said);
        for said in alarms(&self.core, config, &self.placed) {
            self.alarms_said.insert(said);
        }
        self.ahead_due = true;
        if let Some(zone) = zone {
            // The core is told the offset of the new zone at the next tick.
            self.zone = zone;
            self.read_clock_in = Duration::ZERO;
        }
        if hidden || shifted {
            // Tiles drawn for another edge or another shift would only take memory.
            (self.rendered).retain(|(_, profile, _), _| {
                (config.stations.iter())
                    .any(|station| *profile == profile_of(station, profile.size))
            });
        }
        // Pictures the configuration no longer names are forgotten, and so is what was drawn with them.
        let in_use = named::in_config(config);
        self.rendered
            .retain(|(tile, _, _), _| picture_of(tile).is_none_or(|image| in_use.contains(image)));
        self.pictures.use_only(in_use);
        self.keep_shown_images();
        // A lock that a station which comes back takes up again was journaled when it was set.
        self.restoring = true;
        self.step(Input::SetupChanged {
            setup: Box::new(Setup {
                rules: config.rules.clone(),
                screens: config.screens.clone(),
                stations: station_setups(config),
                profiles: config.profiles.clone(),
                household_profile: config.household_profile.clone(),
                items,
                transformers: self.transformers.clone(),
                behaviours: config.behaviours.clone(),
                household_slots: config.household_slots.clone(),
                finished_rule: config.finished_rule,
                gestures: config.gestures,
                series: config.series.clone(),
                collections: config.collections.clone(),
                trees: config.trees.clone(),
                modes: config.modes.clone(),
                scenes: config.scenes.clone(),
                output_accounts: config.output_accounts.clone(),
            }),
        });
        self.restoring = false;
        self.attach_again(&placed);
        self.rename_screens();
        if sent_elsewhere {
            // The core's tiles are the same; their images, or what the devices are sent of them, are not.
            self.draw_again();
        }

        for (number, output) in new_outputs {
            self.outputs.insert(number, output);
            self.refresh_output(number);
        }
        for (number, surface) in new_surfaces {
            self.surfaces.insert(number, surface);
            self.refresh_surface(number);
        }
        // An instance that failed waits to be made anew only while the configuration keeps it as it was: one that it
        // changed was made anew above, and one that it no longer has is gone. What a device was left playing is
        // stopped by an instance of its output under the same key, also one that a change made, within ten minutes of
        // the output's last failure.
        let (sources, outputs, surfaces) = (&self.sources, &self.outputs, &self.surfaces);
        let integrations = &self.integrations;
        self.restarts.retain(|named, _| match named {
            contain::Named::Source(key) => sources.contains_key(key) && !replaced.contains(key),
            contain::Named::Output(number) => outputs.contains_key(number),
            contain::Named::Surface(number) => surfaces.contains_key(number),
            // One that the configuration changes or no longer has is made anew below, or let go.
            contain::Named::Integration(key) => (integrations.get(key))
                .is_some_and(|made| config.integrations.get(key) == Some(&made.instance)),
        });
        self.left_playing
            .retain(|key, _| config.outputs.contains_key(key));
        // Surfaces that left may have ended a clash of names; one that a change replaces keeps it going, and is not
        // said again (found by the review of A4).
        self.say_clashing_names();
        self.say_missing_pins();
        self.aim_probe();
        self.connect();
        // The accounts are the new configuration's, and a new plugin's.
        self.accounts.retain(|source, _| !replaced.contains(source));
        self.read_accounts();
        // The items in sight on the new screens, and those the new rules play, with the accounts signed in now; then
        // what the sources said of their sign-ins while they were asked, and of their reach.
        self.look();
        self.connect();
        self.read_accounts();
        // A search that began again with a new plugin asks for the account the new configuration gives who pressed.
        let again: Vec<(SurfaceId, Vec<NodeAt>)> = (self.searching_nodes.iter())
            .filter(|(_, (pending, _))| {
                (pending.from.iter()).any(|at| replaced.contains(&at.source))
            })
            .map(|(surface, (pending, _))| (*surface, pending.from.clone()))
            .collect();
        for (surface, from) in again {
            let accounts = self.accounts_for(surface, &from);
            if let Some((pending, _)) = self.searching_nodes.get_mut(&surface) {
                pending.accounts = accounts;
            }
        }
        self.integrate(plugins);
        self.pump();
        Ok(true)
    }

    /// Checks a PIN against the identity data on a thread of its own, since a hash that is slow on purpose would
    /// keep the node from its devices meanwhile; its answer comes with [`Node::pump`]. A profile without a PIN kept
    /// is answered at once. A thread that cannot start checks it here.
    fn check_pin(&mut self, profile: ConfigKey, pin: String, check: u32) -> Option<Input> {
        let key = profile.to_string();
        let identity = match &self.identity {
            Some(identity) if identity.has_pin(&key) => identity.clone(),
            kept => {
                let why = match kept {
                    Some(_) => format!(
                        "none is set: set one with `jukeletd pin {key} --state <folder>` and start the node again, \
                         which reads PINs when it starts"
                    ),
                    None => "the node keeps none: it runs without a state folder".into(),
                };
                self.log.push(format!(
                    "a PIN for the profile '{key}' was entered, and {why}"
                ));
                return Some(Input::PinChecked {
                    profile,
                    outcome: PinOutcome::NotSet,
                    check,
                });
            }
        };
        let job = PinJob {
            identity,
            profile,
            pin,
            check,
        };
        // One at a time, since each takes the memory the hash asks for; those of other stations wait their turn, and
        // one the core no longer waits for is dropped when its turn comes (found by the reviews of A3 and A5).
        if self.checking {
            self.waiting
                .retain(|waiting| self.core.awaits_pin(waiting.check));
            self.waiting.push_back(job);
            return None;
        }
        self.start_check(job)
    }

    /// Starts a check on a thread; one that cannot start is checked here, and its answer returned.
    fn start_check(&mut self, job: PinJob) -> Option<Input> {
        let sender = self.pins.0.clone();
        let started = std::thread::Builder::new()
            .name("jukelet-pin".into())
            .spawn({
                let job = job.clone();
                move || {
                    let _ = sender.send(job.answer());
                }
            });
        match started {
            Ok(_) => {
                self.checking = true;
                None
            }
            Err(_) => Some(job.answer()),
        }
    }

    /// Tells the node that time went by. The core has no clock: surfaces dim, a start that is not audible in time
    /// is given up, and whatever else waits for a while, when the program that runs the node says how long it has
    /// been. Time is handed on in tenths of a second, which is finer than anything a household notices, and only
    /// while the core waits for something; a tenth of a second in which nothing changes sends no image. While a key is
    /// down or waits for a second press, time is handed on at every call, so that its gesture keeps the household's
    /// times to within one call.
    pub fn advance(&mut self, elapsed: Duration) {
        const STEP: Duration = Duration::from_millis(100);
        self.running += elapsed;
        match self.read_clock_in.checked_sub(elapsed) {
            Some(left) if !left.is_zero() => self.read_clock_in = left,
            _ => self.read_clock(),
        }
        // The pictures in use are read again now and then, whatever the core waits for.
        self.pictures.advance(elapsed);
        for source in self.sources.values_mut() {
            source.budget.fill(elapsed);
            source.plugin.elapse(elapsed);
        }
        self.heed_sources();
        if !self.soon.is_empty() && self.running.saturating_sub(self.soon_since) >= SOON {
            self.keep_soon();
        }
        self.keep_history();
        self.write_token_uses(false);
        match self.accounts_in.checked_sub(elapsed) {
            Some(left) if !left.is_zero() && !self.accounts_now => self.accounts_in = left,
            _ => self.read_accounts(),
        }
        if let Some(cache) = &self.cache {
            cache.trim_if_wanted();
        }
        self.fetch_artwork(ARTWORK_AT_ONCE);
        for (surface, (item, waited)) in std::mem::take(&mut self.describing) {
            // A press elsewhere, or the surface leaving, gave the press up: nobody waits for the item.
            if self.core.awaits_description(surface, item) {
                self.describe_for_press(surface, item, waited + elapsed);
            }
        }
        for (output, (item, waited)) in std::mem::take(&mut self.describing_next) {
            // A play started on the output meanwhile gave the queue up.
            if self.core.awaits_next(&output, item) {
                self.describe_next(output, item, waited + elapsed);
            }
        }
        // The items in sight are looked at only when what is wanted changed or one of them is due: a tick in which
        // nothing did costs a comparison, not a read of the cache or a pass over what the node knows of them.
        if self.running >= self.look_at_the_latest || self.wanted_now() != self.wanted {
            self.look();
        }
        for (surface, (item, waited)) in std::mem::take(&mut self.listing) {
            // A press elsewhere, a profile switch or the surface leaving gave the list up: nobody waits for it.
            if self.core.awaits_entries(surface, item) {
                self.list_entries(surface, item, waited + elapsed);
            }
        }
        let core = &self.core;
        (self.further).retain(|(surface, node), _| core.keeps_node(*surface, node));
        (self.ahead).retain(|(surface, node)| core.keeps_node(*surface, node));
        // A node shown as the cache kept it is asked of its sources while the core keeps it.
        for ((surface, _), (pending, waited)) in std::mem::take(&mut self.renewing) {
            if self.core.keeps_node(surface, &pending.node) {
                self.list_node(surface, pending, waited + elapsed);
            }
        }
        let wanted: Vec<(SurfaceId, NodeAt)> = (self.further.iter())
            .filter(|(_, further)| further.wanted)
            .map(|(key, _)| key.clone())
            .collect();
        for (surface, node) in wanted {
            self.list_further(surface, node);
        }
        for (surface, (pending, waited)) in std::mem::take(&mut self.listing_nodes) {
            if self.core.awaits_node(surface, &pending.node) {
                self.list_node(surface, pending, waited + elapsed);
            }
        }
        for (surface, (pending, waited)) in std::mem::take(&mut self.searching_nodes) {
            if self.core.awaits_search(surface, &pending.node) {
                self.search_node(surface, pending, waited + elapsed);
            }
        }
        for (series, waited) in std::mem::take(&mut self.listing_series) {
            self.list_series(series, waited + elapsed);
        }
        self.wait_for_marks(elapsed);
        for ((output, item), awaited) in std::mem::take(&mut self.listing_artists) {
            let ArtistAwaited {
                profile,
                mode,
                of,
                waited,
            } = awaited;
            self.list_artist(output, profile, mode, item, of, waited + elapsed);
        }
        self.connect();
        if !self.core.waits() {
            // Nothing is waiting: time that went by before something waits does not count for it.
            self.unspent = Duration::ZERO;
            return;
        }
        self.unspent += elapsed;
        // A key's gestures are timed to the call: a key that is down or waits for a second press is told every bit of
        // time, so that a long press or the window of a double press ends within one call of its time.
        if self.unspent >= STEP || self.core.waits_for_keys() {
            self.pass_unspent();
        }
    }

    /// Reads the clock and gives the reading to the core's time service (ADR 0018), with the offset of the household's
    /// time zone and the time the node has run by what it was told. The next reading is due in [`READ_CLOCK_EVERY`].
    fn read_clock(&mut self) {
        self.read_clock_in = READ_CLOCK_EVERY;
        let Some(clock) = &self.clock else {
            return;
        };
        let wall = clock.read();
        let mut reading = jukelet_core::time::Reading {
            running_ms: u64::try_from(self.running.as_millis()).unwrap_or(u64::MAX),
            unix_ms: wall.unix_ms,
            synchronised: wall.synchronised,
            offset_s: 0,
        };
        // The offset at the time the core will report, which under uncertain time is not the system's: a board that
        // starts in summer with its clock at 1970 must not get the winter's offset (found by the review of A1).
        reading.offset_s = self.zone.offset_s(self.core.time_for(&reading));
        let before = self.core.now().map(|now| now.confidence);
        self.step(Input::ClockRead { reading });
        self.clock_read(wall.synchronised, wall.unix_ms);
        // A time that cannot be relied on is worth a line, and so is one that can be again; a node that starts with
        // a synchronised clock says nothing.
        let after = self.core.now().map(|now| now.confidence);
        match (before, after) {
            (before, Some(Confidence::Uncertain)) if before != after => self.log.push(
                "the clock is not synchronised: the time is uncertain, and the household date moves on only by the \
                 time the node runs"
                    .into(),
            ),
            (Some(Confidence::Uncertain), Some(Confidence::Trusted)) => {
                self.log.push("the clock is synchronised again: the time is trusted".into())
            }
            _ => {}
        }
    }

    /// How many times the node has looked at the items in sight and those to be played, to see which to describe
    /// (D230): at a start, when they change, and when the first lifetime or wait among them ends, not at every tick.
    /// For a measurement of what a tick costs.
    pub fn looks(&self) -> usize {
        self.looks
    }

    /// Gives the node the clock its time service reads (ADR 0018): the machine's ([`crate::clock::SystemClock`]), or a
    /// test's. It is read at once, and every [`READ_CLOCK_EVERY`] of the time [`Node::advance`] is told from then on.
    /// A node without a clock has no time: the household date is not known, and nothing that needs it can happen.
    pub fn use_clock(&mut self, clock: Box<dyn Clock>) {
        self.clock = Some(clock);
        self.read_clock();
    }

    /// What the core's time service says now (ADR 0018): nothing before the node has a clock.
    pub fn time(&self) -> Option<jukelet_core::time::Now> {
        self.core.now()
    }

    /// The node's identifier (F-NODE-3), which its state keeps from the first start on.
    pub fn identifier(&self) -> NodeId {
        self.core.node()
    }

    /// Tells the core the time that went by and that it was not told yet.
    fn pass_unspent(&mut self) {
        if self.unspent.is_zero() {
            return;
        }
        let millis = u32::try_from(self.unspent.as_millis()).unwrap_or(u32::MAX);
        // Less than a millisecond stays for the next call.
        self.unspent -= Duration::from_millis(u64::from(millis));
        if millis > 0 {
            self.step(Input::TimePassed { millis });
        }
    }

    /// Sets the brightness of a surface. A surface that has none to set is left alone.
    fn set_brightness(&mut self, surface: SurfaceId, percent: u8) {
        let found = self.surfaces.values_mut().find_map(|instance| {
            let device = instance.devices.iter().find(|(_, (id, _))| *id == surface);
            device.map(|(device, _)| (device.clone(), &mut instance.plugin))
        });
        let Some((device, plugin)) = found else {
            return;
        };
        let answer = plugin.set_brightness(device.clone(), percent);
        match &answer {
            // Nothing to say: the surface is as bright as asked, or has no brightness to set.
            Ok(()) | Err(PluginError::NotSupported) => {}
            Err(error) => self.log.push(format!(
                "the surface '{device}' did not take the brightness {percent}: {error:?}"
            )),
        }
        if answer.is_err() {
            // The core must know, or it would take the surface for dimmed and spend a press on waking it.
            self.step(Input::BrightnessNotSet { surface });
        }
    }

    /// Describes the items in sight, and those the rules and the queues will play (D230): one the node does not know
    /// is drawn at once from what the cache kept of it, if anything, and one whose source has not said it within the
    /// lifetime it gave, or within [`DESCRIBE_EVERY`] when it gave none, is asked of its source; one whose source
    /// could not say it is asked again when [`Self::ask_after`] says. Nothing else is asked: an item no surface shows
    /// costs its source nothing, and what this costs grows with the keys in sight, not with the items placed.
    fn look(&mut self) {
        // What was described may change what is wanted, as a queue's next entry that turns out to be a folder and is
        // passed over: the entry after it is looked at at once, a few times at most.
        for _ in 0..4 {
            self.look_at(false);
            if self.wanted_now() == self.wanted {
                break;
            }
        }
    }

    /// [`Self::look`], asking only for the items the node knows nothing of when `unknown_only`: what a screen that
    /// opens must wait for before it is drawn, while the description of an item it shows already is renewed after.
    fn look_at(&mut self, unknown_only: bool) {
        self.looks += 1;
        let wanted = self.wanted_now();
        self.sight = self.core.items_in_sight();
        (self.not_in_cache).retain(|id| wanted.contains(id));
        let now = wall();
        let mut from_cache = Vec::new();
        let mut due = Vec::new();
        for &id in &wanted {
            if !self.placed.contains_key(&id) {
                continue;
            }
            let unknown = !self.items.contains_key(&id) && !self.missing.contains(&id);
            // What the cache kept of an item whose source failed is not shown: the item is unavailable.
            let cached = unknown && !self.not_in_cache.contains(&id) && !self.of_failed_source(id);
            let kept = match (&self.cache, cached) {
                (Some(cache), true) => cache.kept(id, now),
                _ => None,
            };
            if cached && kept.is_none() {
                self.not_in_cache.insert(id);
            }
            if let Some(cache) = &self.cache
                && let Some((item, at, lifetime)) = kept
            {
                // Its source is asked at once all the same when it said no lifetime, as a folder of files the node
                // reads at no cost, and when the cache has not its picture, as the cache does not keep where it is.
                let pictured = !item.artwork || cache.has_artwork(id);
                if lifetime.is_some() && pictured {
                    (self.said).insert(id, SaidAt::kept(self.running, now, at, lifetime));
                }
                self.from_cache.insert(id);
                self.items.insert(id, item.clone());
                from_cache.push(item);
            }
            if (self.ask_after.get(&id)).is_some_and(|after| self.running < *after) {
                continue;
            }
            let fresh = (self.said.get(&id)).is_some_and(|said| !said.over(self.running));
            if !fresh && !(unknown_only && self.items.contains_key(&id)) {
                due.push(id);
            }
        }
        if !from_cache.is_empty() {
            self.hand_described(from_cache, Vec::new());
        }
        if !due.is_empty() {
            self.describe_some(&due);
        }
        self.look_at_the_latest = self.next_look(&wanted);
        self.wanted = wanted;
    }

    /// The items in sight, then those the rules and the queues will play, each once.
    fn wanted_now(&self) -> Vec<ItemId> {
        let mut wanted = self.core.items_in_sight();
        for item in self.core.items_to_play() {
            if !wanted.contains(&item) {
                wanted.push(item);
            }
        }
        wanted
    }

    /// When, by the time the node has run, the first of `wanted` is to be asked again: when it may be asked again
    /// after its source could not say it, or when what its source said is over; within [`DESCRIBE_EVERY`] at the
    /// latest, and not before [`DESCRIBE_SOON`] from now, so that an item nothing settles is not looked at each tick.
    fn next_look(&self, wanted: &[ItemId]) -> Duration {
        let mut next = self.running + DESCRIBE_EVERY;
        for id in wanted.iter().filter(|id| self.placed.contains_key(id)) {
            let due = match (self.ask_after.get(id), self.said.get(id)) {
                (Some(after), _) => Some(*after),
                (None, Some(said)) => Some(said.ends()),
                (None, None) => None,
            };
            if let Some(due) = due {
                next = next.min(due);
            }
        }
        next.max(self.running + DESCRIBE_SOON)
    }

    /// Asks the sources of `which` what those items are now, and hands the core what changed.
    fn describe_some(&mut self, which: &[ItemId]) {
        let mut said = Vec::new();
        let Described {
            described,
            unreached,
            away,
            missing,
            failed,
            kept,
            unwritten,
            urls,
            asked,
            unsigned,
        } = describe(
            &mut self.sources,
            &self.config,
            &self.placed,
            which,
            SignIns {
                refusing: &self.refusing,
                signed_in: &self.accounts,
            },
            &mut said,
            self.cache.as_ref(),
        );
        let refused = unsigned.clone();
        self.note_unsigned(&asked, unsigned);
        self.log.extend(unwritten);
        self.learn_artwork_urls(urls);
        let mut handed = Vec::new();
        let mut gone = Vec::new();
        let mut answered = 0;
        let mut changed = 0;
        // What the log says of an item is said when what became of it changed: an item still out of reach, or still
        // missing, is not said again each time it is asked.
        let mut news = BTreeSet::new();
        for (item, lifetime) in described {
            let id = item.id;
            (self.said).insert(id, SaidAt::now(self.running, lifetime));
            self.ask_after.remove(&id);
            self.away.remove(&id);
            let was_cached = self.from_cache.remove(&id);
            if self.unreached.remove(&id) {
                answered += 1;
                news.insert(id);
                // Its artwork that could not be had while its source was away is asked for again at once (found by
                // the reviews of A3's artwork).
                self.pictures.renew(id);
            }
            let was_missing = self.missing.remove(&id);
            if was_missing {
                news.insert(id);
            }
            if self.items.get(&id) == Some(&item) {
                continue;
            }
            // What the node had from its source, or knew was not there, and is otherwise now.
            if (self.items.contains_key(&id) && !was_cached) || was_missing {
                changed += 1;
            }
            news.insert(id);
            self.items.insert(id, item.clone());
            handed.push(item);
        }
        // An item its source cannot say now is shown as the cache kept it, unless the node knows it already.
        let mut shown_kept = BTreeSet::new();
        for item in kept {
            if !self.items.contains_key(&item.id) {
                shown_kept.insert(item.id);
                self.from_cache.insert(item.id);
                self.items.insert(item.id, item.clone());
                handed.push(item);
            }
        }
        for id in &unreached {
            // An item its source described in this run, or said it does not have, and that it cannot say again now
            // stays as it was, and that its source is away is not said (D20): it is asked again after a minute, or in
            // a moment when the source has only not answered yet.
            let known = self.items.contains_key(id) && !self.from_cache.contains(id);
            if (known && !self.unreached.contains(id)) || self.missing.contains(id) {
                let wait = match away.contains(id) || refused.contains(id) {
                    true => DESCRIBE_EVERY,
                    false => DESCRIBE_SOON,
                };
                self.ask_after.insert(*id, self.running + wait);
                continue;
            }
            let first = self.unreached.insert(*id);
            if first {
                news.insert(*id);
                // Taken from the cache when it came into sight, it stays so while its source cannot say it.
                if self.from_cache.contains(id) {
                    shown_kept.insert(*id);
                }
            }
            let wait = match first {
                true => DESCRIBE_SOON,
                false => DESCRIBE_AGAIN,
            };
            self.ask_after.insert(*id, self.running + wait);
            match away.contains(id) {
                true => self.away.insert(*id),
                false => self.away.remove(id),
            };
        }
        for id in missing {
            let first = self.missing.insert(id);
            if first {
                news.insert(id);
            }
            self.ask_after.insert(id, self.running + DESCRIBE_EVERY);
            self.unreached.remove(&id);
            self.away.remove(&id);
            self.from_cache.remove(&id);
            self.said.remove(&id);
            if self.items.remove(&id).is_some() {
                changed += 1;
                gone.push(id);
            } else if first {
                // The core is told of one it never knew too: a queue that took it in passes over it (D230).
                gone.push(id);
            }
        }
        // An item of a source whose plugin failed is unavailable, as one its source does not have, and is asked for
        // again as such an item is; the log said why once, and the cache keeps what it kept of it.
        for id in failed {
            let first = self.missing.insert(id);
            self.ask_after.insert(id, self.running + DESCRIBE_EVERY);
            self.unreached.remove(&id);
            self.away.remove(&id);
            self.from_cache.remove(&id);
            self.said.remove(&id);
            if self.items.remove(&id).is_some() || first {
                gone.push(id);
            }
        }
        (self.log).extend(
            (said.into_iter())
                .filter(|(id, _)| news.contains(id))
                .map(|(_, line)| line),
        );
        self.log.extend(from_the_cache(&shown_kept));
        if answered > 0 {
            self.log.push(format!(
                "items described now that their sources have answered: {answered}"
            ));
        }
        if changed > 0 {
            self.log
                .push(format!("items that changed at their sources: {changed}"));
        }
        if !handed.is_empty() || !gone.is_empty() {
            self.hand_described(handed, gone);
        }
    }

    /// Asks again at once for the items in sight whose sources could not reach them, as when the network comes back.
    fn ask_unreached_now(&mut self) {
        for id in &self.unreached {
            self.ask_after.remove(id);
        }
        self.look();
    }

    /// Hands the core what sources said of some items, or that they do not have them (`gone`): only those, so that
    /// what this costs does not grow with the items placed.
    fn hand_described(&mut self, items: Vec<Item>, gone: Vec<ItemId>) {
        self.titles.extend(titles_of(&items));
        self.aim_probe();
        self.step(Input::ItemsDescribed { items, gone });
        self.pump();
        self.say_alarms();
    }

    /// Says once each rule of the clock the node runs that would play an item whose source, as the node knows it now,
    /// does not let it play by itself at a set time (`no-alarm`): it is refused each time it fires.
    fn say_alarms(&mut self) {
        for (rule, what) in alarms(&self.core, &self.config, &self.placed) {
            let line = alarm_said(&rule, &what);
            if self.alarms_said.insert((rule, what)) {
                self.log.push(line);
            }
        }
    }

    /// Asks the source of `item`, placed in the configuration, what it is, for a press on `surface` that waits for it
    /// ([`Effect::DescribeItem`]), and tells the core when it is known or cannot be had ([`Input::ItemDescribed`]).
    fn describe_for_press(&mut self, surface: SurfaceId, item: ItemId, waited: Duration) {
        self.describing.remove(&surface);
        match self.describe_now(item, waited, "the press on") {
            Asked::Answered(refused) => self.step(Input::ItemDescribed {
                surface,
                item,
                refused,
            }),
            Asked::Waiting => {
                // Not there at once: the core marks the key busy while it is waited for (ADR 0038).
                if waited.is_zero() {
                    self.step(Input::ListAwaited { surface });
                }
                self.describing.insert(surface, (item, waited));
            }
        }
    }

    /// Asks the source of `item`, an entry a queue on `output` goes on to that the node does not know yet, what it is
    /// ([`Effect::DescribeNext`]), and tells the core when it is known or cannot be had ([`Input::NextDescribed`]). One
    /// its source said it does not have is not asked again: the queue passes over it.
    fn describe_next(&mut self, output: ConfigKey, item: ItemId, waited: Duration) {
        self.describing_next.remove(&output);
        let answer = match self.missing.contains(&item) {
            true => Asked::Answered(None),
            false => self.describe_now(item, waited, "the queue at"),
        };
        match answer {
            Asked::Answered(refused) => self.step(Input::NextDescribed {
                output,
                item,
                refused,
            }),
            Asked::Waiting => {
                self.describing_next.insert(output, (item, waited));
            }
        }
    }

    /// Asks the source of `item`, placed in the configuration, for its forms and its description as a press does, past
    /// a wait of its service as a play is (D172), and hands what it says to the core ([`Input::ItemsDescribed`]). A
    /// source that answers later, or whose service asks to wait no longer than a list is waited for, is waited for, for
    /// [`LISTING_WAIT`] since `waited` began. Otherwise the answer is none when the item is known now or its source said
    /// it does not have it, or why it could not be had: what refuses `what` and the item, for the log.
    fn describe_now(&mut self, item: ItemId, waited: Duration, what: &str) -> Asked {
        let Some(placed) = (self.placed.get(&item)).and_then(|at| self.config.items.get(*at))
        else {
            return Asked::Answered(None);
        };
        let placed = placed.clone();
        let (account, _) = account_to_describe(&self.config, &self.accounts, &placed.source, item);
        let instance = self
            .sources
            .get_mut(&placed.source)
            .expect("validation checked that the source exists");
        let kind = instance.instance.plugin.clone();
        let before = std::mem::replace(&mut instance.plugin.through, true);
        let answer = (instance.plugin)
            .forms(placed.external.clone(), account.clone())
            .and_then(|forms| {
                let described = (instance.plugin).get(placed.external.clone(), account.clone())?;
                Ok((described, forms))
            });
        instance.plugin.through = before;
        match answer {
            Ok((described, forms)) => {
                let cache_for = described.cache_for;
                let mut said = Vec::new();
                let (described, url) = described_item(&placed, &kind, described, &forms, &mut said);
                self.log.extend(said.into_iter().map(|(_, line)| line));
                if let Some(cache) = &self.cache
                    && let Err(error) = cache.keep_for(&described, cache_for, wall())
                    && cache.first_failure()
                {
                    self.log.push(error);
                }
                self.learn_artwork_urls(BTreeMap::from([(item, url)]));
                (self.said).insert(item, SaidAt::now(self.running, cache_for));
                self.ask_after.remove(&item);
                self.unreached.remove(&item);
                self.away.remove(&item);
                self.missing.remove(&item);
                self.from_cache.remove(&item);
                self.items.insert(item, described.clone());
                self.hand_described(vec![described], Vec::new());
                Asked::Answered(None)
            }
            Err(PluginError::Timeout) if waited < LISTING_WAIT => Asked::Waiting,
            Err(PluginError::RateLimited(seconds))
                if waited < LISTING_WAIT && u64::from(seconds) <= LISTING_WAIT.as_secs() =>
            {
                Asked::Waiting
            }
            Err(error) => {
                let title = self.titles.get(&item).cloned().unwrap_or_default();
                let why = match &error {
                    PluginError::RateLimited(seconds) => {
                        format!("its service asks to wait {seconds} s")
                    }
                    PluginError::Timeout => {
                        format!("it did not answer within {} s", LISTING_WAIT.as_secs())
                    }
                    error => format!("{error:?}"),
                };
                self.log.push(format!(
                    "source '{}' did not say what '{}' is: {why}; {what} '{title}' was refused",
                    placed.source, placed.external
                ));
                Asked::Answered(refusal_of(&error, &placed.source))
            }
        }
    }

    /// Notes which of the items `asked` for their sources answered `authorisation-needed` for, and tells the core at
    /// the next tick if that changed.
    fn note_unsigned(&mut self, asked: &BTreeSet<ItemId>, unsigned: BTreeSet<ItemId>) {
        let before = self.unsigned_items.clone();
        self.unsigned_items.retain(|id| !asked.contains(id));
        self.unsigned_items.extend(unsigned);
        self.accounts_now |= self.unsigned_items != before;
    }

    /// Handles everything the plugins have reported, and what follows from it, until nothing is left. Returns
    /// how many reports were handled.
    pub fn pump(&mut self) -> usize {
        // What a plugin that panicked had is taken for gone first: what it reported before is dropped with it.
        self.contain();
        self.fetch_artwork(ARTWORK_AT_ONCE);
        self.take_pictures();
        self.take_pin_checks();
        self.take_requests();
        if self.ahead_due {
            self.make_ahead();
        }
        self.take_speech();
        let mut handled = 0;
        loop {
            // Taken out in its own statement, so that the queue is free while the report is handled.
            let report = self.queue.pop();
            let Some(report) = report else { break };
            handled += 1;
            match report {
                Report::DevicesChanged(Origin::Output(output)) => self.refresh_output(output),
                Report::DevicesChanged(Origin::Surface(surface)) => self.refresh_surface(surface),
                Report::Key {
                    surface,
                    device,
                    row,
                    column,
                    down,
                } => {
                    let known = self.surfaces.get(&surface);
                    let Some(&(id, keys)) = known.and_then(|known| known.devices.get(&device))
                    else {
                        continue;
                    };
                    if row < keys.rows && column < keys.columns {
                        let key =
                            usize::from(row) * usize::from(keys.columns) + usize::from(column);
                        // The time that went by before the key moved counts before it, not towards its gesture.
                        self.pass_unspent();
                        self.key_moved();
                        if self.detailed {
                            let moved = if down { "down" } else { "up" };
                            let line = format!("{} went {moved}", self.key_logged(id, key));
                            self.log.trace(line);
                        }
                        self.step(match down {
                            true => Input::KeyDown { surface: id, key },
                            false => Input::KeyUp { surface: id, key },
                        });
                    }
                }
                Report::Volume {
                    output,
                    device,
                    percent,
                } => {
                    let known = self.outputs.get(&output);
                    if let Some(key) = known.and_then(|known| known.devices.get(&device)).cloned() {
                        self.step(Input::VolumeChanged {
                            output: key,
                            percent,
                        });
                    }
                }
                Report::Transport {
                    output,
                    device,
                    play,
                    state,
                } => {
                    let known = self.outputs.get(&output);
                    let Some(key) = known.and_then(|known| known.devices.get(&device)).cloned()
                    else {
                        continue;
                    };
                    let mut line = format!(
                        "the output '{key}' says request {play} is {}",
                        trace::transport(state)
                    );
                    match self.core.play_on(&key) {
                        Some(now) if now.0 == play => {}
                        Some(now) => {
                            line.push_str(&format!(", which is not its request now ({})", now.0))
                        }
                        None => line.push_str(", and no request of Jukelet's is on it now"),
                    }
                    self.log.trace(line);
                    let state = match state {
                        Reported::Transitioning => Transport::Transitioning,
                        Reported::Playing => Transport::Playing,
                        Reported::Paused => Transport::Paused,
                        Reported::Stopped => Transport::Stopped,
                    };
                    self.step(Input::TransportChanged {
                        output: key,
                        play: PlayId(play),
                        state,
                    });
                }
                Report::Position {
                    output,
                    device,
                    play,
                    position,
                } => {
                    let known = self.outputs.get(&output);
                    let Some(key) = known.and_then(|known| known.devices.get(&device)).cloned()
                    else {
                        continue;
                    };
                    self.heard_position(&key, PlayId(play), &position);
                    self.step(Input::PositionChanged {
                        output: key,
                        play: PlayId(play),
                        elapsed_ms: position.elapsed_ms,
                        duration_ms: position.duration_ms,
                    });
                }
                Report::Metadata {
                    output,
                    device,
                    play,
                    metadata,
                } => {
                    let known = self.outputs.get(&output);
                    let Some(key) = known.and_then(|known| known.devices.get(&device)).cloned()
                    else {
                        continue;
                    };
                    let title = (metadata.title.as_deref())
                        .map_or(String::new(), |title| format!(" '{title}'"));
                    let artist = (metadata.artist.as_deref())
                        .map_or(String::new(), |artist| format!(" by '{artist}'"));
                    self.log.trace(format!(
                        "the output '{key}' says request {play} plays{title}{artist}"
                    ));
                    self.step(Input::MetadataChanged {
                        output: key,
                        play: PlayId(play),
                        title: metadata.title,
                        artist: metadata.artist,
                    });
                }
                Report::Foreign {
                    output,
                    device,
                    playing,
                } => {
                    let known = self.outputs.get(&output);
                    let Some(key) = known.and_then(|known| known.devices.get(&device)).cloned()
                    else {
                        continue;
                    };
                    // Where it is goes nowhere: nothing of it is recorded (ADR 0014).
                    let playing = playing.map(|foreign| jukelet_core::Foreign {
                        state: match foreign.state {
                            Reported::Transitioning => Transport::Transitioning,
                            Reported::Playing => Transport::Playing,
                            Reported::Paused => Transport::Paused,
                            Reported::Stopped => Transport::Stopped,
                        },
                        title: foreign.metadata.title,
                        artist: foreign.metadata.artist,
                    });
                    let said = (playing.as_ref()).map(|foreign| foreign.state);
                    self.step(Input::ForeignChanged {
                        output: key.clone(),
                        playing,
                    });
                    let line = match (said, self.core.foreign(&key), self.core.play_on(&key)) {
                        (None, ..) => format!(
                            "the output '{key}' says nothing of someone else's plays there now"
                        ),
                        (Some(state), Some(_), _) => format!(
                            "the output '{key}' says someone else's playback is {} there",
                            trace::state(state)
                        ),
                        (Some(state), None, Some(play)) => format!(
                            "the output '{key}' says someone else's playback is {} there; passed over while \
                             request {} of Jukelet's is on it",
                            trace::state(state),
                            play.0
                        ),
                        (Some(state), None, None) => format!(
                            "the output '{key}' says someone else's playback is {} there; passed over",
                            trace::state(state)
                        ),
                    };
                    if self.foreign_said.get(&key) != Some(&line) {
                        self.foreign_said.insert(key, line.clone());
                        self.log.trace(line);
                    }
                }
            }
        }
        self.step_integrations();
        handled
    }

    /// Says in the log how far an output says its request played: the first position of a request, and one that
    /// went back or jumped ahead of the time that passed, as a seek or a start from the beginning does; with the
    /// detailed level, every one.
    fn heard_position(&mut self, output: &ConfigKey, play: PlayId, position: &Position) {
        let elapsed = position.elapsed_ms;
        let before = (self.heard).insert(output.clone(), (play, elapsed, self.running));
        let moved = match before {
            Some((was, at, then)) if was == play => {
                let passed = u64::try_from((self.running - then).as_millis()).unwrap_or(u64::MAX);
                if elapsed < at {
                    Some(format!(", back from {}", trace::position(at)))
                } else if elapsed > at.saturating_add(passed).saturating_add(trace::JUMP_MS) {
                    Some(format!(", ahead from {}", trace::position(at)))
                } else {
                    None
                }
            }
            _ => Some(String::new()),
        };
        if moved.is_none() && !self.detailed {
            return;
        }
        let of = (position.duration_ms)
            .map_or(String::new(), |ms| format!(" of {}", trace::position(ms)));
        self.log.trace(format!(
            "the output '{output}' says request {} is at {}{of}{}",
            play.0,
            trace::position(elapsed),
            moved.unwrap_or_default()
        ));
    }

    /// The node is about to stop: where every session is in its item is kept, as a pause keeps it (ADR 0012), so is
    /// the running time counted towards a date that jumped ahead, the marks of favourites kept to send are given up,
    /// and no instance that failed is made anew. The program that runs
    /// the node calls it before it ends.
    pub fn shut_down(&mut self) {
        self.shutting_down = true;
        self.keep_waiting_at_stop();
        self.write_token_uses(true);
        self.step(Input::ShuttingDown);
        self.keep_soon();
        // The ends that shutting down wrote, and what came before them, go into the totals.
        self.fold_at_stop();
        // The marks kept to send are in memory only: each is given up, and the log says where it stays.
        self.give_up_marks(": the node stopped");
    }

    /// Makes an announcement heard on an output (ADR 0021): it waits for the output with the others asked for there,
    /// and plays in the first way the output declares and what it plays allows. What came of it is said in the events
    /// ([`Event::Announcing`], [`Event::Announced`], [`Event::NotSpoken`]) and, when it was not spoken, in the log.
    pub fn announce(&mut self, request: jukelet_core::announce::Request) {
        self.step(Input::Announce { request });
        self.pump();
    }

    /// The domain events since the last call, in order.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Adds a line to the log, for what the server saw go wrong.
    #[cfg(feature = "native")]
    pub(crate) fn note(&mut self, line: String) {
        self.log.push(line);
    }

    /// Adds a line of the log's detailed level, if the log has it: what the server was asked for and sent.
    #[cfg(feature = "native")]
    pub(crate) fn note_detail(&mut self, line: String) {
        if self.detailed {
            self.log.trace(line);
        }
    }

    /// What went wrong since the last call, in words: an item a source does not have, a device that refused
    /// an image. Diagnostics get a proper home with the event log of the panel.
    pub fn take_log(&mut self) -> Vec<String> {
        let lines = self.log.take();
        (lines.into_iter())
            .filter_map(|(traced, line)| (!traced).then_some(line))
            .collect()
    }

    /// Every line of the log since the last call, in its order: what [`take_log`](Self::take_log) gives, and the
    /// lines that follow a press from its key to what the output says of it (NF-OBS-2), with those of the detailed
    /// level where [`log_in_detail`](Self::log_in_detail) put them in. What a program prints.
    pub fn take_lines(&mut self) -> Vec<String> {
        let lines = self.log.take();
        lines.into_iter().map(|(_, line)| line).collect()
    }

    /// Puts the lines of the log's detailed level into it from now on, or leaves them out, as a node does unless
    /// told (NF-OBS-2).
    pub fn log_in_detail(&mut self, detailed: bool) {
        self.detailed = detailed;
        #[cfg(feature = "native")]
        if detailed {
            crate::server::DETAILED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// A key as the log names it: its number, row and column, and its surface.
    fn key_named(&self, surface: SurfaceId, key: usize) -> String {
        match self.surface_of(surface) {
            Some((name, grid)) => trace::key(name, key, Some(grid.columns)),
            None => trace::key("?", key, None),
        }
    }

    /// A key of a PIN's screen as the log names it, by its surface only.
    fn pin_key_named(&self, surface: SurfaceId) -> String {
        trace::pin_key(self.surface_of(surface).map_or("?", |(name, _)| name))
    }

    /// A key as the log names it where it moved: by its surface only where the core keeps which key it is secret.
    fn key_logged(&self, surface: SurfaceId, key: usize) -> String {
        match self.core.keeps_secret(surface, key) {
            true => self.pin_key_named(surface),
            false => self.key_named(surface, key),
        }
    }

    /// The name of a surface's device and its grid.
    fn surface_of(&self, surface: SurfaceId) -> Option<(&str, KeyGrid)> {
        (self.surfaces.values())
            .flat_map(|instance| instance.devices.iter())
            .find(|(_, (id, _))| *id == surface)
            .map(|(name, (_, grid))| (name.as_str(), *grid))
    }

    /// Waits until the pictures asked for so far have been read, at most `timeout`, and draws them; says
    /// whether all were read in time. For tests and benchmarks only, with the feature `test-support`: it blocks
    /// the node's thread, and a program has no need of it, because [`Node::pump`] draws what has been read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_pictures(&mut self, timeout: Duration) -> bool {
        self.fetch_artwork(usize::MAX);
        let all = self.pictures.wait(timeout);
        self.pump();
        all
    }

    /// Draws again the keys whose pictures were read, changed or became unreadable since the last look, and
    /// logs what cannot be shown.
    fn take_pictures(&mut self) {
        let (changed, log) = self.pictures.take();
        self.log.extend(log);
        if let Some(reason) = self.cache.as_ref().and_then(Cache::take_unsaid) {
            self.log.push(reason);
        }
        // Tiles drawn with a picture of an item that was forgotten would only take memory; the keys that show them
        // keep what they show until they are drawn again.
        let forgotten: BTreeSet<u64> = self.pictures.take_forgotten().into_iter().collect();
        if !forgotten.is_empty() {
            (self.rendered).retain(|(_, _, number), _| {
                number.is_none_or(|number| !forgotten.contains(&number))
            });
            self.keep_shown_images();
        }
        if changed.is_empty() {
            return;
        }
        // Tiles drawn with a picture that is gone would only take memory.
        let before: BTreeSet<u64> = changed.iter().filter_map(|change| change.before).collect();
        self.rendered
            .retain(|(_, _, number), _| number.is_none_or(|number| !before.contains(&number)));
        let images: BTreeSet<ImageRef> = changed.into_iter().map(|change| change.image).collect();
        let surfaces: Vec<SurfaceId> = self.sent.keys().copied().collect();
        for surface in surfaces {
            self.redraw(surface, &images);
        }
        self.keep_shown_images();
    }

    /// Keeps of the images served to clients only those of tiles that are drawn and kept, or shown now: an image
    /// of a picture that changed, or of a configuration that is gone, would otherwise stay for as long as the node
    /// runs (found by the review of B4). A client that asks for an image no surface shows any more is told there
    /// is none.
    fn keep_shown_images(&mut self) {
        let kept: BTreeSet<&String> = (self.rendered.values().map(|(_, hash)| hash))
            .chain(
                self.screens
                    .values()
                    .flat_map(|shown| shown.keys.iter().map(|key| &key.tile)),
            )
            .collect();
        self.images.retain(|hash, _| kept.contains(hash));
    }

    /// Draws again the keys of a surface whose tiles show one of `images`, and tells the clients of the API.
    fn redraw(&mut self, surface: SurfaceId, images: &BTreeSet<ImageRef>) {
        let Some(tiles) = self.sent.get(&surface).cloned() else {
            return;
        };
        let keys: Vec<usize> = (tiles.iter().enumerate())
            .filter(|(_, tile)| picture_of(tile).is_some_and(|image| images.contains(image)))
            .map(|(index, _)| index)
            .collect();
        if keys.is_empty() {
            return;
        }
        let found = self.surfaces.values().find_map(|instance| {
            let device = instance.devices.iter().find(|(_, (id, _))| *id == surface);
            device.map(|(device, (_, keys))| (device.clone(), *keys))
        });
        let Some((device, grid)) = found else { return };
        let drawn: Vec<(usize, Image, String, bool)> = (keys.iter())
            .map(|&index| {
                let profile = profile_of(self.station_shown_on(surface), grid.image_width);
                let (image, hash) = self.draw(&tiles[index], profile);
                (index, image, hash, self.shows_as_given(&tiles[index]))
            })
            .collect();
        let (shift, background) = (self.station_shown_on(surface).shift, self.theme.background);
        let plugin = self.surfaces.values_mut().find_map(|instance| {
            let ours = instance.devices.values().any(|(id, _)| *id == surface);
            ours.then_some(&mut instance.plugin)
        });
        let Some(plugin) = plugin else { return };
        let mut log = Vec::new();
        let refused = self.core.refusal(surface);
        let refusal_at = |index| {
            (refused.filter(|(key, _)| *key == index)).map(|(_, why)| api::key_refusal(why))
        };
        let taken = self.taken.entry(surface).or_default();
        taken.resize(tiles.len(), None);
        for (index, image, hash, given) in drawn {
            let row = (index / usize::from(grid.columns)) as u8;
            let column = (index % usize::from(grid.columns)) as u8;
            let image = for_device(image, shift, background);
            taken[index] = match plugin.set_key_image(device.clone(), row, column, image) {
                Ok(()) => Some((hash.clone(), shift)),
                // The failure of the surface is said once, not for every key.
                Err(_) if plugin.failed() => None,
                Err(error) => {
                    log.push(format!(
                        "the surface '{device}' refused the image of key {row}, {column}: {error:?}"
                    ));
                    None
                }
            };
            if let Some(key) = self
                .screens
                .get_mut(&surface)
                .and_then(|shown| shown.keys.get_mut(index))
            {
                *key = api::key(&tiles[index], hash, given, refusal_at(index));
            }
        }
        self.log.extend(log);
        if let (Some(shown), Ok(named)) = (self.screens.get(&surface), device.parse()) {
            self.changes.push(stream::Event::SurfaceChanged {
                surface: named,
                screen: shown.clone(),
            });
        }
    }

    fn step(&mut self, input: Input) {
        // The core is told which items wait for a sign-in before it is told what shows them, so that an entry listed
        // while its account is not signed in says so from its first image on.
        if matches!(
            input,
            Input::EntriesListed { .. }
                | Input::NodeListed { .. }
                | Input::NodeSearched { .. }
                | Input::SeriesListed { .. }
                | Input::SetupChanged { .. }
        ) {
            self.tell_accounts();
        }
        // What someone else plays on an output is remembered as the core keeps it, so that a report the core passed
        // over is not told to it again after a start that failed; an output that attaches or goes starts with none,
        // and the log says again what it reports of someone else's playback after it comes back.
        let foreign = match &input {
            Input::ForeignChanged { output, .. } => Some(output.clone()),
            Input::OutputAttached { output, .. } | Input::OutputDetached { output } => {
                self.elsewhere.remove(output);
                self.foreign_said.remove(output);
                None
            }
            _ => None,
        };
        let outputs = self.core.step(input);
        // What a press was comes first, then what came of it.
        let acts: Vec<String> = (self.core.acts().iter())
            .map(|act| {
                let key = match act.pin {
                    true => self.pin_key_named(act.surface),
                    false => self.key_named(act.surface, act.key),
                };
                trace::act(act, &key, &self.titles)
            })
            .collect();
        for line in acts {
            self.log.trace(line);
        }
        if let Some(output) = foreign {
            match self.core.foreign(&output) {
                Some(kept) => self.elsewhere.insert(output, kept.clone()),
                None => self.elsewhere.remove(&output),
            };
        }
        // A step that brings other items into sight, as a press that opens a screen or turns a page, has them described
        // before the surface is drawn, so that each key is drawn once with what is known of it (D230). A step within
        // such a step leaves that to the outer one; one that changes no item in sight, as a press that plays, is
        // carried out as it comes.
        let shows = (outputs.iter()).any(|output| {
            matches!(
                output,
                CoreOutput::Effect(Effect::ShowTiles {
                    screen: ScreenId::Library(_),
                    ..
                })
            )
        });
        if !shows || self.holding.is_some() || self.core.items_in_sight() == self.sight {
            self.carry_out(outputs, true);
            // A step within another leaves its surfaces to the outer one, which draws them first.
            if self.holding.is_none() {
                self.settle_refusals();
            }
            return;
        }
        self.holding = Some(BTreeMap::new());
        self.carry_out(outputs, true);
        self.look_at(true);
        for (surface, (screen, page, pages, tiles)) in self.holding.take().unwrap_or_default() {
            self.show_tiles(surface, screen, page, pages, tiles);
        }
        self.look();
        self.settle_refusals();
    }

    /// Gives each key that the API says a surface shows the reason the core keeps now for its refused play, and tells
    /// the clients of the API of a surface whose keys changed so. A press refused again on a key that showed a refusal
    /// already, for another reason or after a refusal of something else, changes no tile, so no tiles are sent for it.
    fn settle_refusals(&mut self) {
        let mut changed = Vec::new();
        for (surface, shown) in &mut self.screens {
            let refusal = self.core.refusal(*surface);
            let mut differs = false;
            for (index, key) in shown.keys.iter_mut().enumerate() {
                let why = (refusal.filter(|(at, _)| *at == index))
                    .filter(|_| key.live == jukelet_api::surface::Live::Refused)
                    .map(|(_, why)| api::key_refusal(why));
                if key.refused != why {
                    key.refused = why;
                    differs = true;
                }
            }
            if differs {
                changed.push(*surface);
            }
        }
        for surface in changed {
            let device = self.surfaces.values().find_map(|instance| {
                let device = instance.devices.iter().find(|(_, (id, _))| *id == surface);
                device.map(|(device, _)| device.clone())
            });
            let named = device.and_then(|device| device.parse().ok());
            if let (Some(shown), Some(named)) = (self.screens.get(&surface), named) {
                self.changes.push(stream::Event::SurfaceChanged {
                    surface: named,
                    screen: shown.clone(),
                });
            }
        }
    }

    /// Takes what the sources answered about signing in since this was last done (F-SRC-9). After a call that was
    /// answered `authorisation-needed` the sources are asked for their accounts at the next tick. A source of which
    /// more than one call was refused and none answered asks for a sign-in as a whole from now on, until it answers
    /// a call; a single call that is refused says nothing of the source's other items.
    fn heed_sources(&mut self) {
        self.keep_waits();
        for (key, source) in &mut self.sources {
            // Said once for a wait, when it begins: what the source would be asked meanwhile is not asked.
            if let Some(seconds) = source.plugin.wait_begun.take() {
                self.log.push(format!(
                    "source '{key}': its service asks to wait {seconds} s; the source is not asked until then, and \
                     what is known of its items stays"
                ));
            }
            let said = source.plugin.take_said();
            self.accounts_now |= said.refused;
            match said.out {
                Some(true) => self.accounts_now |= self.refusing.insert(key.clone()),
                Some(false) => self.accounts_now |= self.refusing.remove(key),
                None => {}
            }
        }
    }

    /// Asks every source that the configuration gives accounts which of them are signed in (F-SRC-9), says in the
    /// log what changed, and tells the core. An account of the configuration that its source does not name is not
    /// signed in, and the log says once that the source does not know it, as no sign-in mends that. A source that
    /// does not answer keeps what it said before. When an account is signed in again, the items its source could
    /// not describe meanwhile are asked for at once, so that the tiles recover without a restart. The next asking is
    /// due in [`ACCOUNTS_EVERY`].
    fn read_accounts(&mut self) {
        self.heed_sources();
        self.accounts_in = ACCOUNTS_EVERY;
        self.accounts_now = false;
        // What was kept of sources that the configuration does not have any more is let go.
        let configured = |key: &ConfigKey| self.config.sources.contains_key(key);
        self.accounts_unsaid.retain(|key, _| configured(key));
        self.accounts_unknown.retain(|key, _| configured(key));
        self.refusing.retain(|key| configured(key));
        self.redirects.retain(|key, _| {
            (self.config.sources.get(key)).is_some_and(|source| !source.accounts.is_empty())
        });
        let mut now = BTreeMap::new();
        let mut said_now = BTreeMap::new();
        let mut back = false;
        let mut again = Vec::new();
        for (key, written) in &self.config.sources {
            if written.accounts.is_empty() {
                self.accounts_unsaid.remove(key);
                self.accounts_unknown.remove(key);
                continue;
            }
            let Some(instance) = self.sources.get_mut(key) else {
                continue;
            };
            // The redirect address is the source's to say, from its settings; one it cannot say now stays as it was.
            match instance.plugin.redirect_address() {
                Ok(Some(redirect)) => {
                    self.redirects.insert(key.clone(), redirect);
                }
                Ok(None) => {
                    self.redirects.remove(key);
                }
                Err(_) => {}
            }
            let before = self.accounts.get(key);
            let states = match instance.plugin.accounts() {
                Ok(states) => states,
                Err(error) => {
                    let reason = format!("{error:?}");
                    if self.accounts_unsaid.get(key) != Some(&reason) {
                        self.log.push(format!(
                            "source '{key}' did not say which of its accounts are signed in ({reason}); they \
                             count as it last said"
                        ));
                        self.accounts_unsaid.insert(key.clone(), reason);
                    }
                    if let Some(before) = before {
                        now.insert(key.clone(), before.clone());
                    }
                    if let Some(before) = self.accounts_said.get(key) {
                        said_now.insert(key.clone(), before.clone());
                    }
                    continue;
                }
            };
            self.accounts_unsaid.remove(key);
            let unknown: BTreeSet<Slug> = (written.accounts.keys())
                .filter(|account| !states.iter().any(|state| state.account == account.as_str()))
                .cloned()
                .collect();
            if self.accounts_unknown.get(key) != Some(&unknown) && !unknown.is_empty() {
                let listed = |names: Vec<String>| match names.is_empty() {
                    true => "none".to_owned(),
                    false => names.join(", "),
                };
                self.log.push(format!(
                    "the source '{key}' does not know these accounts of the configuration: {}; it names: {}. \
                     Their tiles wait for a sign-in that cannot come: correct `sources.{key}.accounts`, or take the \
                     accounts away if the source has none",
                    listed(unknown.iter().map(Slug::to_string).collect()),
                    listed(states.iter().map(|state| state.account.clone()).collect()),
                ));
            }
            let mut signed = BTreeMap::new();
            for account in written.accounts.keys() {
                let signed_in = (states.iter())
                    .any(|state| state.account == account.as_str() && state.authorised);
                let was = before.and_then(|before| before.get(account)).copied();
                match (was, signed_in) {
                    // That the source does not know the account was said, and is not a sign-in that ran out.
                    (None | Some(true), false) if unknown.contains(account) => {}
                    (None | Some(true), false) => self.log.push(format!(
                        "the account '{account}' of the source '{key}' is not signed in: its tiles say so, and \
                         play again once it is"
                    )),
                    (Some(false), true) => {
                        back = true;
                        again.push((key.clone(), account.to_string()));
                        self.log.push(format!(
                            "the account '{account}' of the source '{key}' is signed in again: its tiles play \
                             again"
                        ));
                    }
                    _ => {}
                }
                signed.insert(account.clone(), signed_in);
            }
            match unknown.is_empty() {
                true => self.accounts_unknown.remove(key),
                false => self.accounts_unknown.insert(key.clone(), unknown),
            };
            now.insert(key.clone(), signed);
            let said: BTreeMap<Slug, AccountSaid> = (written.accounts.keys())
                .filter_map(|account| {
                    let state = states
                        .iter()
                        .find(|state| state.account == account.as_str())?;
                    let said = (
                        state.expires_at,
                        state.not_kept.clone(),
                        state.expires_unknown.clone(),
                    );
                    (said != (None, None, None)).then(|| (account.clone(), said))
                })
                .collect();
            // That a sign-in would not outlive the node is said once when it begins and once when it is over.
            let signed_in = |account: &Slug| {
                (now.get(key)).and_then(|signed| signed.get(account)) == Some(&true)
            };
            for account in written.accounts.keys() {
                let not_kept = |said: Option<&BTreeMap<Slug, AccountSaid>>| {
                    said.and_then(|said| said.get(account))
                        .and_then(|(_, not_kept, _)| not_kept.clone())
                };
                let (was, now) = (not_kept(self.accounts_said.get(key)), not_kept(Some(&said)));
                match (was, now) {
                    (None, Some(why)) => self.log.push(format!(
                        "the sign-in of the account '{account}' of the source '{key}' is not kept and ends when \
                         the node stops: {why}"
                    )),
                    (Some(_), None) if signed_in(account) => self.log.push(format!(
                        "the sign-in of the account '{account}' of the source '{key}' is kept again"
                    )),
                    _ => {}
                }
            }
            said_now.insert(key.clone(), said);
        }
        self.accounts = now;
        self.accounts_said = said_now;
        // Who signed in again may be another person at the service than before.
        for (source, account) in again {
            self.forget_marks(
                &source,
                &account,
                ": the account was signed in again, maybe by someone else",
            );
        }
        // The sign-ins the program keeps are read for the notices when they are asked for. That they cannot be
        // read, so that no notice names one that nothing uses, is said once, and once when it is over.
        let unread = (self.kept_sign_ins.as_ref()).and_then(|kept| kept.kept().err());
        if unread != self.kept_unread {
            self.log.push(match &unread {
                Some(reason) => format!(
                    "what is kept of sign-ins cannot be read, so the notices do not list a kept sign-in that \
                     nothing uses: {reason}"
                ),
                None => "what is kept of sign-ins can be read again".into(),
            });
            self.kept_unread = unread;
        }
        if back && !self.unreached.is_empty() {
            self.ask_unreached_now();
            // What the sources answered just now counts at once: a source that answers again does not refuse.
            self.heed_sources();
            self.accounts_now = false;
        }
        // A source that refuses while none of its accounts says why: said once, and once when it is over.
        let explained = |key: &ConfigKey| {
            (self.accounts.get(key)).is_some_and(|accounts| accounts.values().any(|signed| !signed))
        };
        let unexplained: BTreeSet<ConfigKey> = (self.refusing.iter())
            .filter(|key| !explained(key))
            .cloned()
            .collect();
        for key in unexplained.difference(&self.refusing_said) {
            self.log.push(format!(
                "the source '{key}' answers that it needs a sign-in, and no account of it in the configuration is \
                 signed out: all its tiles say so until it answers again"
            ));
        }
        for key in self.refusing_said.difference(&unexplained) {
            if !self.refusing.contains(key) && self.config.sources.contains_key(key) {
                self.log.push(format!(
                    "the source '{key}' answers again without asking for a sign-in: its tiles play again"
                ));
            }
        }
        self.refusing_said = unexplained;
        self.tell_accounts();
    }

    /// Tells the core of every source whose service asks for a sign-in: one that the configuration gives accounts,
    /// with those that are not signed in, one that refuses calls for want of a sign-in while no account of it
    /// says which, and one that refused an item of the configuration, with those items. Each comes with the items of it that the node knows: those of the configuration, described or
    /// not, and the entries the source listed. Nothing when that is what the core was last told.
    fn tell_accounts(&mut self) {
        let sources: Vec<SourceSignIns> = (self.config.sources.iter())
            .filter_map(|(source, written)| {
                let unsigned: Vec<Slug> = (self.accounts.get(source).into_iter().flatten())
                    .filter(|(_, signed_in)| !**signed_in)
                    .map(|(account, _)| account.clone())
                    .collect();
                let refuses = self.refusing.contains(source) && unsigned.is_empty();
                let refused: Vec<ItemId> = (self.unsigned_items.iter())
                    .filter(|item| self.placed_at(**item).is_some_and(|(at, _)| at == *source))
                    .copied()
                    .collect();
                if written.accounts.is_empty() && !refuses && refused.is_empty() {
                    return None;
                }
                let named = (self.config.items.iter())
                    .filter(|item| item.source == *source)
                    .map(|item| item.id);
                let listed = (self.entries_at.iter())
                    .filter(|(_, (at, _))| at == source)
                    .map(|(item, _)| *item);
                let items: BTreeSet<ItemId> = named.chain(listed).collect();
                Some(SourceSignIns {
                    source: source.clone(),
                    unsigned,
                    refuses,
                    refused,
                    items: items.into_iter().collect(),
                })
            })
            .collect();
        if sources == self.told_accounts {
            return;
        }
        self.told_accounts = sources.clone();
        self.step(Input::Authorisation { sources });
    }

    /// Carries out what a step of the core gave. A store that did not take a batch is told to the core after it, so
    /// that the core's answer is a step of its own, but only when `tell` says so: a batch that fails while the core
    /// answers such a failure is said in the log alone, so that a store that keeps failing cannot make the node step
    /// without end (found by the review of B1).
    fn carry_out(&mut self, outputs: Vec<CoreOutput>, tell: bool) {
        let mut failed = Vec::new();
        let mut checked = Vec::new();
        let mut pins = Vec::new();
        let mut blocked = Vec::new();
        // The entries at which a queue ended for an account that streams elsewhere: their refusal is said once, as the
        // queue's end.
        let ended: Vec<(ItemId, jukelet_core::Refusal)> = (outputs.iter())
            .filter_map(|output| match output {
                CoreOutput::Event(Event::QueueEnded {
                    item,
                    reason: reason @ jukelet_core::Refusal::AccountBusy { .. },
                    ..
                }) => Some((*item, reason.clone())),
                _ => None,
            })
            .collect();
        for output in outputs {
            match output {
                CoreOutput::Event(event) => {
                    // Not swallowed: the tiles say that it did not play, and the log says why.
                    match &event {
                        Event::PlayPauseUnanswered { output } => {
                            let seconds = jukelet_core::TOGGLE_ANSWER.as_secs();
                            self.log.push(format!(
                                "the output '{output}' did not say within {seconds} s whether it paused or went on; \
                                 the key is marked as refused"
                            ));
                        }
                        Event::StartTimedOut { output, item } => {
                            // A start that never became audible may be a stream the network no longer brings.
                            if let Some(probe) = &self.probe {
                                probe.ask();
                            }
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            let seconds = jukelet_core::STARTING_TIMEOUT.as_secs();
                            self.log.push(format!(
                                "the output '{output}' did not make '{title}' audible within {seconds} s; it was \
                                 told to stop"
                            ));
                        }
                        // A key that changed nothing for want of a volume is worth a line; the ceiling and silence
                        // are what the keys are for, and say so on the key.
                        Event::VolumeRefused {
                            surface,
                            output,
                            reason: jukelet_core::VolumeRefusal::Unknown,
                            ..
                        } => {
                            let who = match surface {
                                Some(_) => "the volume key",
                                None => "a rule's action",
                            };
                            self.log.push(format!(
                                "the output '{output}' has not said its volume, or has none to set; {who} did nothing"
                            ))
                        }
                        Event::VolumeRefused {
                            surface,
                            output,
                            reason: jukelet_core::VolumeRefusal::OutputUnavailable,
                            ..
                        } => {
                            let who = match surface {
                                Some(_) => "the volume key",
                                None => "a rule's action",
                            };
                            self.log.push(format!("the output '{output}' is not there; {who} did nothing"))
                        }
                        Event::VolumeCapped {
                            surface,
                            output,
                            asked,
                            ceiling,
                            rule,
                        } => {
                            let whose = match rule {
                                Some(rule) => format!("the ceiling of the rule '{rule}'"),
                                None => "the station's ceiling".into(),
                            };
                            let who = match surface {
                                Some(_) => "a key",
                                None => "a rule's action",
                            };
                            self.log.push(format!(
                                "{who} asked for the volume {asked} on '{output}', above {whose}; it is set to \
                                 {ceiling}"
                            ))
                        }
                        // A press a rule refused names the rule (ADR 0009), so that a user finds why.
                        Event::PlayRefused {
                            surface,
                            item,
                            reason: jukelet_core::Refusal::Restricted { rule, feedback },
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            let badge = feedback.badge.as_str();
                            self.log.push(match surface {
                                Some(_) => format!(
                                    "the rule '{rule}' does not let '{title}' play now; the key was refused \
                                     ({badge})"
                                ),
                                None => format!(
                                    "the rule '{rule}' does not let '{title}' play now; a rule's action did not \
                                     play it"
                                ),
                            })
                        }
                        // A queue that ended because its next entry waits for a sign-in says so (F-SRC-9): nobody
                        // pressed, so no key says it. A queue a rule ended is in the rule log.
                        Event::QueueEnded {
                            output,
                            item,
                            reason: jukelet_core::Refusal::AuthorisationNeeded { source, account },
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            let why = match account {
                                Some(account) => format!(
                                    "the account '{account}' of the source '{source}' is not signed in"
                                ),
                                None => format!("the source '{source}' needs a sign-in"),
                            };
                            self.log.push(format!(
                                "the queue on '{output}' ended before '{title}': {why}"
                            ))
                        }
                        // A rule's action that did not play for want of a sign-in says which.
                        Event::PlayRefused {
                            surface: None,
                            item,
                            reason: jukelet_core::Refusal::AuthorisationNeeded { source, account },
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            self.log.push(match account {
                                Some(account) => format!(
                                    "a rule's action did not play '{title}': the account '{account}' of the \
                                     source '{source}' is not signed in"
                                ),
                                None => format!(
                                    "a rule's action did not play '{title}': the source '{source}' needs a \
                                     sign-in"
                                ),
                            })
                        }
                        // A queue that ended because its next entry would stream with an account that streams on
                        // another output says which (F-OUT-6).
                        Event::QueueEnded {
                            output: on,
                            item,
                            reason:
                                jukelet_core::Refusal::AccountBusy {
                                    source,
                                    account,
                                    output,
                                },
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            self.log.push(format!(
                                "the queue on '{on}' ended before '{title}': the account '{account}' of the source \
                                 '{source}' streams on '{output}'"
                            ))
                        }
                        // So does a press or a rule's action that was refused for it, but not once more the entry
                        // at which a queue ended.
                        Event::PlayRefused {
                            surface,
                            item,
                            reason:
                                reason @ jukelet_core::Refusal::AccountBusy {
                                    source,
                                    account,
                                    output,
                                },
                        } if !ended.contains(&(*item, reason.clone())) => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            let what = match surface {
                                Some(_) => "the key was refused",
                                None => "a rule's action did not play it",
                            };
                            self.log.push(format!(
                                "'{title}' would stream with the account '{account}' of the source '{source}', \
                                 which streams on '{output}'; {what}"
                            ))
                        }
                        // A rule of the clock that would play an item which may not play by itself at a set time names
                        // the rule and the item (ADR 0015).
                        Event::PlayRefused {
                            item,
                            reason: jukelet_core::Refusal::NoAlarm { rule },
                            ..
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            self.log.push(format!(
                                "the rule '{rule}' did not play '{title}': its source does not let it play by itself \
                                 at a set time (no-alarm)"
                            ))
                        }
                        // A rule written for a private profile that switched the station away from it before it
                        // played says so, without naming the profile (F-PRF-3).
                        Event::PlayRefused {
                            surface: None,
                            item,
                            reason: jukelet_core::Refusal::OwnerNotActive,
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            self.log.push(format!(
                                "a rule's action did not play '{title}': it plays for a private profile that is no \
                                 longer active on the station"
                            ))
                        }
                        // A rule's action that did not play says why (D101): the press's own refusals are on its key.
                        Event::PlayRefused {
                            surface: None,
                            item,
                            reason,
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            self.log.push(format!(
                                "a rule's action did not play '{title}': {reason:?}"
                            ))
                        }
                        // A node a rule does not let be explored names the rule too (D124).
                        Event::ExploreRefused {
                            node,
                            rule,
                            feedback,
                            ..
                        } => {
                            let badge = feedback.badge.as_str();
                            self.log.push(format!(
                                "the rule '{rule}' does not let '{node}' be explored now; the key was refused \
                                 ({badge})"
                            ))
                        }
                        // A screen a limit closes names the rule too (D145).
                        Event::ScreenRefused {
                            screen,
                            rule,
                            feedback,
                            ..
                        } => {
                            let badge = feedback.badge.as_str();
                            self.log.push(format!(
                                "the rule '{rule}' closes the screen '{screen}' now; the key was refused ({badge})"
                            ))
                        }
                        // Going on with what someone else plays, which a rule denies now, names the rule too.
                        Event::ResumeRefused {
                            output,
                            rule,
                            feedback,
                            ..
                        } => {
                            let badge = feedback.badge.as_str();
                            self.log.push(format!(
                                "the rule '{rule}' does not let what someone else plays on '{output}' go on now; \
                                 the key was refused ({badge})"
                            ))
                        }
                        Event::RuleFired { rule, station } => self.log.push(format!(
                            "the rule '{rule}' fired on the station '{station}'"
                        )),
                        Event::ScheduleSkipped { rule, why, .. } => self.log.push(match why {
                            jukelet_core::schedule::Skipped::Uncertain => format!(
                                "the schedule of the rule '{rule}' came while the time is uncertain; it did not fire"
                            ),
                            jukelet_core::schedule::Skipped::Late => format!(
                                "the schedule of the rule '{rule}' was missed longer ago than its catch-up; it is \
                                 skipped"
                            ),
                        }),
                        Event::WebhookCalled { hook } => {
                            self.log.push(format!("the webhook '{hook}' was called"));
                        }
                        Event::HttpRequestDone {
                            rule,
                            station,
                            request,
                            outcome,
                        } => {
                            let of = match rule {
                                Some(rule) => format!("of the rule '{rule}'"),
                                None => "of a press".into(),
                            };
                            self.log.push(match outcome {
                                RequestOutcome::Answered { status } => format!(
                                    "the request '{request}' {of} on the station '{station}' was answered with \
                                     HTTP {status}"
                                ),
                                RequestOutcome::Failed { reason } => format!(
                                    "the request '{request}' {of} on the station '{station}' had no answer: \
                                     {reason}"
                                ),
                            })
                        }
                        Event::RuleChainCut { rule, station } => self.log.push(format!(
                            "the rule '{rule}' was set off on the station '{station}' by rules that set one another \
                             off; it did not fire"
                        )),
                        Event::ModeStarted {
                            station,
                            mode,
                            from,
                            until_ms,
                        } => {
                            let from = match from {
                                Some(from) if from == mode => ", again, with a new end".to_string(),
                                Some(from) => format!(", in place of '{from}'"),
                                None => String::new(),
                            };
                            let until = until_ms.map_or(String::new(), |until| {
                                format!("; it ends at {until} ms since 1970")
                            });
                            self.log.push(format!(
                                "the mode '{mode}' is active on the station '{station}'{from}{until}"
                            ))
                        }
                        Event::ModeNotStarted { station, mode } => self.log.push(format!(
                            "the mode '{mode}' did not start on the station '{station}': it has an end, and the node \
                             has not read a clock yet"
                        )),
                        Event::ModeEnded { station, mode, why } => {
                            let why = match why {
                                jukelet_core::ModeEnding::Stopped => "it was stopped",
                                jukelet_core::ModeEnding::RanOut => "its end came",
                                jukelet_core::ModeEnding::Removed => "the configuration no longer has it",
                                jukelet_core::ModeEnding::Replaced => "another mode started",
                            };
                            self.log.push(format!(
                                "the mode '{mode}' ended on the station '{station}': {why}"
                            ))
                        }
                        Event::TimerNotStarted { station, timer } => self.log.push(format!(
                            "the timer '{timer}' of the station '{station}' did not start: the node has not read a \
                             clock yet"
                        )),
                        Event::TimerStarted {
                            station,
                            timer,
                            deadline_ms,
                        } => self.log.push(format!(
                            "a rule started the timer '{timer}' of the station '{station}'; it runs out at \
                             {deadline_ms} ms since 1970"
                        )),
                        Event::TimerRanOut { station, timer } => self.log.push(format!(
                            "the timer '{timer}' of the station '{station}' ran out"
                        )),
                        Event::TimerCancelled { station, timer } => self.log.push(format!(
                            "a rule cancelled the timer '{timer}' of the station '{station}'"
                        )),
                        Event::FadeStarted { output, fade_ms } => self.log.push(format!(
                            "'{output}' fades out over {} s, then stops",
                            fade_ms / 1000
                        )),
                        Event::FadeCancelled { output } => self.log.push(format!(
                            "the fade of '{output}' ended before its time; its volume is set back"
                        )),
                        Event::OverrunStarted {
                            station,
                            rule,
                            deadline_ms,
                        } => self.log.push(format!(
                            "the rule '{rule}' denies what plays on the station '{station}'; it goes on until \
                             {deadline_ms} ms since 1970"
                        )),
                        Event::OverrunOver { station, rule } => self.log.push(format!(
                            "the overrun of the rule '{rule}' on the station '{station}' is over: what plays fades \
                             out and stops"
                        )),
                        Event::Undone { .. } => self
                            .log
                            .push("oops: what played before the last press is back".into()),
                        Event::OopsRefused { .. } => self
                            .log
                            .push(
                                "oops was refused: no press was kept, its household.oops-within passed, or what \
                                 played before cannot play again"
                                    .into(),
                            ),
                        Event::NotSpoken {
                            output,
                            reason,
                            ..
                        } => {
                            let why = match reason {
                                Unspoken::OutputUnavailable => "the output is not there".to_owned(),
                                Unspoken::NotPlayable(reason) => {
                                    format!("the output plays none of the clip's forms: {reason:?}")
                                }
                                Unspoken::NoStrategy => {
                                    "the output has no way to make it heard over what it plays".to_owned()
                                }
                                Unspoken::TooLate => "it waited longer than it may".to_owned(),
                                Unspoken::NotHeard => match self.refusal.take() {
                                    Some(reason) => format!("it was not heard: {reason}"),
                                    None => "the output did not make it heard".to_owned(),
                                },
                                // A newer one of its kind is said instead.
                                Unspoken::Replaced => String::new(),
                                Unspoken::NoVoice => {
                                    "the profile has no voice, nor has the household, and the text no \
                                     recording"
                                        .to_owned()
                                }
                                Unspoken::NotMade(reason) => {
                                    format!("its sound cannot be made: {reason}")
                                }
                            };
                            if !why.is_empty() {
                                self.log.push(format!(
                                    "cannot speak now on the output '{output}': {why}"
                                ));
                            }
                        }
                        Event::RestoreFailed { output, item } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            self.log.push(format!(
                                "the output '{output}' did not play '{title}' again after an announcement; it is \
                                 left paused where it was"
                            ));
                        }
                        Event::StepsRefused { step, .. } => self.log.push(format!(
                            "a press was refused at its step {}, and none of its steps ran",
                            step + 1
                        )),
                        Event::SceneRefused {
                            station,
                            scene,
                            step,
                        } => self.log.push(format!(
                            "the scene '{scene}' asked for on the station '{station}' was refused at its step {}, \
                             and none of its steps ran",
                            step + 1
                        )),
                        Event::CallRefused { output } => self.log.push(format!(
                            "a call of the API on the playback of '{output}' was refused, and changed nothing"
                        )),
                        Event::TimeWentBack {
                            by_ms,
                            since_trusted: false,
                        } => self.log.push(format!(
                            "the clock is synchronised and {} behind the uncertain time the node had, which was \
                             never trusted: the time goes back to it, and the household date with it (ADR 0033)",
                            span(*by_ms)
                        )),
                        Event::TimeWentBack {
                            by_ms,
                            since_trusted: true,
                        } => self.log.push(format!(
                            "the clock is synchronised: the time goes back {}, as the system's clock was ahead when \
                             the node started, but no further than the last trusted time moved on by the time the \
                             node ran; the household date stays (ADR 0033)",
                            span(*by_ms)
                        )),
                        Event::StartFailed { output, item } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            // The plugin's reason, when the request failed as it was handed over.
                            self.log.push(match self.refusal.take() {
                                Some(reason) => format!("'{title}' did not play: {reason}"),
                                None => format!(
                                    "the output '{output}' stopped '{title}' before it was audible; it did not play"
                                ),
                            });
                        }
                        Event::PlaysAfterEnd {
                            output,
                            item,
                            stopped,
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            let then = match stopped {
                                true => "it was told to stop again".to_owned(),
                                false => format!(
                                    "it was told to stop {} times and is no longer told to stop, nor is this said \
                                     again; a stop through the API reaches it while the output stays attached",
                                    jukelet_core::STOPS_AFTER_END
                                ),
                            };
                            self.log.push(format!(
                                "the output '{output}' plays '{title}', which Jukelet had ended; {then}"
                            ));
                        }
                        Event::SeriesRefreshed {
                            series,
                            entries,
                            added,
                            lost,
                        } if *added > 0 || *lost > 0 => self.log.push(format!(
                            "the series '{series}' was listed: {entries} entries, {added} of them new, {lost} no \
                             longer at its source"
                        )),
                        Event::CollectionEmpty { collection, .. } => self.log.push(format!(
                            "the collection '{collection}' has nothing to play now; its key was marked"
                        )),
                        Event::StateNotRead { collection, key } => self.log.push(format!(
                            "the record '{key}' of the node's {collection} could not be read and is passed over"
                        )),
                        Event::ProfileSwitched {
                            station,
                            profile,
                            from,
                            why,
                        } => {
                            let why = match why {
                                jukelet_core::Switch::Asked => "",
                                jukelet_core::Switch::Returned => &format!(
                                    ", because nobody touched the station for as long as '{from}' allows"
                                ),
                                jukelet_core::Switch::Unselectable => {
                                    ", because the configuration no longer lets it choose that profile"
                                }
                                jukelet_core::Switch::Rule => ", because a rule switched it",
                            };
                            self.log.push(format!(
                                "the station '{station}' listens as the profile '{profile}' now, in place of \
                                 '{from}'{why}"
                            ))
                        }
                        Event::PinRefused {
                            surface,
                            station,
                            profile,
                            failures,
                        } => {
                            self.log.push(format!(
                                "a wrong PIN for the profile '{profile}' on the station '{station}': {failures} in \
                                 a row"
                            ));
                            blocked.push((station.clone(), Blocking::WrongPin {
                                profile: profile.clone(),
                                surface: self.surface_name(*surface),
                                failures: *failures,
                            }));
                        }
                        Event::SwitchingLocked { station, seconds } => {
                            self.log.push(format!(
                                "wrong PINs lock the switching of the station '{station}' to profiles with a PIN \
                                 for {seconds} s"
                            ));
                            // A lock kept from before the start was journaled when it was set.
                            if !self.restoring {
                                blocked.push((station.clone(), Blocking::Locked { seconds: *seconds }));
                            }
                            self.refused.retain(|(on, _)| on != station);
                        }
                        Event::SwitchingUnlocked { station } => {
                            self.refused.retain(|(on, _)| on != station)
                        }
                        Event::SurfaceRefused { surface, station } => self.log.push(format!(
                            "the surface '{}' belongs to the station '{station}', which the node does not run",
                            self.surface_name(*surface).unwrap_or_default()
                        )),
                        Event::ProfileSwitchRefused {
                            station,
                            profile,
                            why: jukelet_core::SwitchRefusal::Locked,
                            surface,
                        } if self.refused.insert((station.clone(), profile.clone())) => {
                            blocked.push((station.clone(), Blocking::Refused {
                                profile: profile.clone(),
                                surface: surface.and_then(|surface| self.surface_name(surface)),
                            }));
                        }
                        // What a press did that the lines above do not say, for the chain of a press (NF-OBS-2).
                        Event::SurfaceWoke { surface } => self.log.trace(format!(
                            "the surface '{}' woke; the press did nothing else",
                            self.surface_name(*surface).unwrap_or_default()
                        )),
                        Event::ScreenShown {
                            surface,
                            screen,
                            page,
                        } => self.log.trace(format!(
                            "the surface '{}' shows the screen '{screen}', page {}",
                            self.surface_name(*surface).unwrap_or_default(),
                            page + 1
                        )),
                        Event::PlayRefused {
                            surface: Some(_),
                            item,
                            reason,
                        } => {
                            let title = self.titles.get(item).map_or("an item", String::as_str);
                            self.log.trace(format!("the core: the press does not play '{title}': {reason:?}"));
                        }
                        Event::SeriesRefused { .. }
                        | Event::SkipRefused { .. }
                        | Event::PlayPauseRefused { .. }
                        | Event::ProfileSwitchRefused { .. }
                        | Event::SwitchHeld { .. }
                        | Event::FavouriteRefused { .. }
                        | Event::SayRefused { .. }
                        | Event::ItemNotPinned { .. }
                        | Event::StartCancelled { .. } => self.log.trace(format!("the core: {event:?}")),
                        _ => {}
                    }
                    self.follow(&event);
                    self.events.push(event);
                }
                CoreOutput::Effect(Effect::ShowTiles {
                    surface,
                    screen,
                    page,
                    pages,
                    tiles,
                }) => {
                    // While a starting node describes what its surfaces show first, the tiles wait, so that each
                    // key is drawn once with what is known of it.
                    if let Some(held) = &mut self.holding {
                        held.insert(surface, (screen, page, pages, tiles));
                        continue;
                    }
                    self.show_tiles(surface, screen, page, pages, tiles);
                }
                CoreOutput::Effect(Effect::Play {
                    output,
                    play,
                    item,
                    plan,
                    start_ms,
                    account,
                }) => {
                    let title = self.titles.get(&item).cloned().unwrap_or_default();
                    self.log.trace(format!(
                        "the core: play '{title}' ({item}) on the output '{output}' as request {}, {}",
                        play.0,
                        trace::from(start_ms)
                    ));
                    let account = account.map(|account| account.to_string());
                    self.play(&output, play, &plan, title, (start_ms, account), None);
                }
                CoreOutput::Effect(Effect::PlayClip {
                    output,
                    play,
                    plan,
                    title,
                }) => {
                    self.log.trace(format!(
                        "the core: play the clip '{title}' on the output '{output}' as request {}",
                        play.0
                    ));
                    self.play(&output, play, &plan, title, (0, None), None);
                }
                CoreOutput::Effect(Effect::Overlay {
                    output,
                    play,
                    plan,
                    title,
                    strategy,
                }) => {
                    self.log.trace(format!(
                        "the core: play the clip '{title}' over what the output '{output}' plays ({strategy:?}) as \
                         request {}",
                        play.0
                    ));
                    self.play(&output, play, &plan, title, (0, None), Some(strategy));
                }
                CoreOutput::Effect(Effect::Stop { output }) => {
                    self.log
                        .trace(format!("the core: stop the output '{output}'"));
                    self.stop_output(&output);
                }
                CoreOutput::Effect(Effect::Pause { output }) => {
                    self.log
                        .trace(format!("the core: pause the output '{output}'"));
                    self.pause_output(&output, true);
                }
                CoreOutput::Effect(Effect::Resume { output }) => {
                    self.log
                        .trace(format!("the core: the output '{output}' goes on"));
                    self.pause_output(&output, false);
                }
                CoreOutput::Effect(Effect::SetVolume { output, percent }) => {
                    self.set_volume(&output, percent);
                }
                CoreOutput::Effect(Effect::SetBrightness { surface, percent }) => {
                    self.set_brightness(surface, percent);
                }
                CoreOutput::Effect(Effect::Store { batch }) => self.keep(batch, &mut failed),
                CoreOutput::Effect(Effect::StoreSoon { writes }) => {
                    if self.soon.is_empty() {
                        self.soon_since = self.running;
                    }
                    self.soon.extend(writes);
                }
                CoreOutput::Effect(Effect::CheckPin {
                    profile,
                    pin,
                    check,
                }) => {
                    if let Some(answer) = self.check_pin(profile, pin, check) {
                        checked.push(answer);
                    }
                }
                CoreOutput::Effect(Effect::Pin {
                    surface,
                    key,
                    item,
                    screen,
                    placement,
                    order,
                }) => pins.push((surface, key, item, screen, placement, order)),
                CoreOutput::Effect(Effect::ListEntries { surface, item }) => {
                    self.list_entries(surface, item, Duration::ZERO);
                }
                CoreOutput::Effect(Effect::DescribeNext { output, item }) => {
                    self.describe_next(output, item, Duration::ZERO);
                }
                CoreOutput::Effect(Effect::DescribeItem { surface, item }) => {
                    self.describe_for_press(surface, item, Duration::ZERO);
                }
                CoreOutput::Effect(Effect::ListNode {
                    surface,
                    node,
                    from,
                }) => {
                    let accounts = self.accounts_for(surface, &from);
                    let pending = PendingNode::new(node, from, accounts);
                    self.list_node(surface, pending, Duration::ZERO);
                }
                CoreOutput::Effect(Effect::SearchNode {
                    surface,
                    node,
                    from,
                    prefixes,
                }) => {
                    let accounts = self.accounts_for(surface, &from);
                    let pending = PendingSearch::new(node, from, accounts, prefixes);
                    self.search_node(surface, pending, Duration::ZERO);
                }
                CoreOutput::Effect(Effect::ListSeries { series }) => {
                    self.list_series(series, Duration::ZERO);
                }
                CoreOutput::Effect(Effect::ListArtist {
                    output,
                    profile,
                    mode,
                    item,
                    of,
                }) => self.list_artist(output, profile, mode, item, of, Duration::ZERO),
                CoreOutput::Effect(Effect::MarkFavourite {
                    profile,
                    modes,
                    item,
                    favourite,
                }) => self.mark_favourite(profile, modes, item, favourite),
                CoreOutput::Effect(Effect::SendRequest {
                    rule,
                    station,
                    request,
                }) => {
                    if let Some(answer) = self.send_request(rule, station, request) {
                        checked.push(answer);
                    }
                }
                CoreOutput::Effect(Effect::Speak {
                    output,
                    message,
                    language,
                    voice,
                    kind,
                    priority,
                    within_ms,
                    surface,
                }) => {
                    let said = Said {
                        output,
                        kind,
                        priority,
                        within_ms,
                        surface,
                        asked: web_time::Instant::now(),
                        number: 0,
                    };
                    if let Some(answer) = self.speak(said, &message, language, voice.as_ref()) {
                        checked.push(answer);
                    }
                }
            }
        }
        for (station, what) in blocked {
            self.journal_blocked(station, what, &mut failed);
        }
        self.publish();
        // What came of a PIN is a step of its own, as the answer of a device is.
        for answer in checked {
            let answer = self.core.step(answer);
            self.carry_out(answer, tell);
        }
        // A pin changes the configuration, which is applied before the core hears what came of it.
        for (surface, key, item, screen, placement, order) in pins {
            let placed = self.pin(item, &screen, &placement, order);
            let answer = self.core.step(Input::Pinned {
                surface,
                key,
                item,
                screen,
                placed,
            });
            self.carry_out(answer, tell);
        }
        if tell {
            for (reason, writes) in failed {
                let answer = self.core.step(Input::StoreFailed { reason, writes });
                self.carry_out(answer, false);
            }
        }
    }

    /// Where the configuration places an item at its source, by the index of its items: its source and its path there.
    pub(super) fn placed_at(&self, item: ItemId) -> Option<(ConfigKey, String)> {
        let known = self
            .placed
            .get(&item)
            .and_then(|at| self.config.items.get(*at))?;
        Some((known.source.clone(), known.external.clone()))
    }

    /// Places an item on a screen of the library, as a change of the household's configuration documents (ADR 0044,
    /// F-EXP-6): the placement `placement` of `screen`, with this order and the item as its source names it. Whether
    /// it was placed; why not is said in the log.
    fn pin(&mut self, item: ItemId, screen: &ConfigKey, placement: &Slug, order: i32) -> bool {
        let at = self
            .placed_at(item)
            .or_else(|| self.entries_at.get(&item).cloned());
        let Some((source, external)) = at else {
            self.log.push(format!(
                "the node does not know where the item {item} is at its source any more; it was not pinned to \
                 '{screen}'"
            ));
            return false;
        };
        let path = [
            "screens",
            &screen.to_string(),
            "placements",
            placement.as_str(),
        ]
        .map(String::from)
        .to_vec();
        let value = serde_json::json!({
            "order": order,
            "item": { "source": source.to_string(), "path": external },
        });
        let change = jukelet_api::config::Change {
            edits: vec![jukelet_api::config::Edit::Set { path, value }],
            session: None,
            description: Some(format!("pinned '{external}' to the screen '{screen}'")),
        };
        let author = Author {
            who: None,
            how: jukelet_api::config::StepKind::Node,
            session: None,
            description: change.description.clone(),
            references: Vec::new(),
        };
        match self.change_household_documents(&change, author) {
            Ok(()) => {
                self.log.push(format!(
                    "the item '{external}' of the source '{source}' was pinned to the screen '{screen}'"
                ));
                true
            }
            Err(error) => {
                self.log.push(format!(
                    "the item '{external}' of the source '{source}' was not pinned to the screen '{screen}': {}",
                    error.message
                ));
                false
            }
        }
    }

    /// Asks the source of a container for its entries, at most [`ENTRIES`] of them, each with the forms its source
    /// offers it in, and gives the core what it says. A source that cannot list them is said in the log, and the core
    /// marks the key that was pressed.
    ///
    /// A source that asks on a thread of its own answers `timeout` until its answer comes: it is asked again as time
    /// goes by, for [`LISTING_WAIT`] since the press. A press elsewhere meanwhile leaves the answer unused by the core.
    fn list_entries(&mut self, surface: SurfaceId, item: ItemId, waited: Duration) {
        self.listing.remove(&surface);
        self.forget_entries();
        let at = self
            .placed_at(item)
            .or_else(|| self.entries_at.get(&item).cloned());
        let title = self.titles.get(&item).cloned().unwrap_or_default();
        let Some((source, external)) = at else {
            self.log.push(format!(
                "the node does not know where '{title}' is listed any more; its entries were not shown"
            ));
            self.step(Input::EntriesNotListed { surface, item });
            return;
        };
        let mut said = Vec::new();
        // A list to show is exploration; the entries of what plays are asked without waiting for the budget.
        let counted = self.core.awaits_entries_to_show(surface, item);
        // The library is that of who pressed (contract 0.11).
        let account = self.account_for(&source, Some(surface), Some(item));
        // An artist entered to play is listed by the first tracks of its albums, so that the press is answered soon:
        // the others are asked for once a track plays. It is waited for as long as they are.
        let tracks = self.core.awaits_tracks_of_artist(surface, item);
        let wait = if tracks { ARTIST_WAIT } else { LISTING_WAIT };
        let listed = match self.sources.get_mut(&source) {
            Some(instance) if tracks => {
                artist_albums(instance, &external, account.as_deref(), &mut said, true)
                    .map(Option::unwrap_or_default)
            }
            Some(instance) => children(
                instance,
                &external,
                account.as_deref(),
                &mut said,
                counted,
                !counted,
            ),
            None => Err(Listing::Failed(format!(
                "there is no source '{source}' any more"
            ))),
        };
        let listed = match listed {
            Err(Listing::Wait) if waited < wait => {
                self.listing.insert(surface, (item, waited));
                // Not there at once: the core marks the key busy while it is waited for (ADR 0038).
                if waited.is_zero() {
                    self.step(Input::ListAwaited { surface });
                }
                return;
            }
            Err(Listing::Wait) => Err(format!("it did not answer within {} s", wait.as_secs())),
            Err(Listing::Failed(reason)) => Err(reason),
            Ok(listed) => Ok(listed),
        };
        (self.log).extend(
            said.into_iter()
                .map(|line| format!("source '{source}', {line}")),
        );
        match listed {
            Ok(listed) => {
                let (entries, released) = self.take_entries(&source, account.as_deref(), listed);
                self.step(Input::EntriesListed {
                    surface,
                    item,
                    entries,
                    released,
                });
            }
            Err(reason) => {
                self.log.push(format!(
                    "source '{source}' did not list the entries of '{title}': {reason}"
                ));
                self.step(Input::EntriesNotListed { surface, item });
            }
        }
    }

    /// Takes what a source listed for `account` as entries: their titles, the addresses of their artwork, where they
    /// are at the source and the account they were listed for are kept, and they are returned as the core's items,
    /// with the moments of release of those that are dated.
    fn take_entries(
        &mut self,
        source: &ConfigKey,
        account: Option<&str>,
        listed: Vec<Listed>,
    ) -> (Vec<Item>, BTreeMap<ItemId, i64>) {
        let mut entries = Vec::with_capacity(listed.len());
        let mut released = BTreeMap::new();
        for entry in listed {
            self.titles.insert(entry.item.id, entry.item.title.clone());
            let url = BTreeMap::from([(entry.item.id, entry.artwork_url)]);
            self.learn_artwork_urls(url);
            self.entries_at
                .insert(entry.item.id, (source.clone(), entry.external));
            self.note_listed_for(entry.item.id, account);
            if let Some(when) = entry.released {
                released.insert(entry.item.id, when);
            }
            entries.push(entry.item);
        }
        (entries, released)
    }

    /// Asks the trees of the sources of the nodes `from` for what is below each, or for a tree's roots, and gives the
    /// core what they say for `node`: at most [`ENTRIES`] child nodes and as many entries of each, each entry with the
    /// forms its source offers it in. A node of a source's tree is its own `from`; a node of a tree of the
    /// configuration lists those it names (D116). A source without a tree, or whose tree cannot list a node, is said in
    /// the log; when none of them lists, the core marks the key that was pressed.
    ///
    /// A tree that answers `timeout` is asked again as time goes by, for [`LISTING_WAIT`] since the press, as the
    /// entries of a container are; all of them are asked again, from the answers their sources keep.
    fn list_node(&mut self, surface: SurfaceId, mut pending: PendingNode, waited: Duration) {
        // A node renewed behind a screen does not take the place of what a press on the surface waits for.
        if (self.listing_nodes.get(&surface))
            .is_some_and(|(waiting, _)| waiting.node == pending.node)
            || !pending.shown
        {
            self.listing_nodes.remove(&surface);
        }
        self.renewing.remove(&(surface, pending.node.clone()));
        self.further.remove(&(surface, pending.node.clone()));
        self.forget_entries();
        let now = wall();
        // Each node `from` is listed until it has a page to show; one that answered is neither asked nor said in the
        // log again while another is waited for, and one that answered `timeout` goes on from the page it left off.
        for index in 0..pending.from.len() {
            let asked = pending.from[index].clone();
            let account = pending.accounts.get(&pending.from[index].source).cloned();
            let progress = &mut pending.progress[index];
            if progress.ready() {
                continue;
            }
            let mut said = Vec::new();
            let mut grew = false;
            while !progress.ready() {
                let paged = match self.sources.get_mut(&asked.source) {
                    Some(instance) => page(
                        instance,
                        asked.node.as_deref(),
                        account.as_deref(),
                        progress,
                        &mut said,
                    ),
                    None => Err(Listing::Failed(format!(
                        "there is no source '{}' any more",
                        asked.source
                    ))),
                };
                match paged {
                    Ok(()) => grew = true,
                    Err(Listing::Wait) => break,
                    Err(Listing::Failed(reason)) => progress.failed = Some(reason),
                }
            }
            (self.log).extend(
                said.into_iter()
                    .map(|line| format!("source '{}', {line}", asked.source)),
            );
            if grew {
                let progress = &pending.progress[index];
                self.keep_node(&asked, account.as_deref(), progress, now);
            }
            // A node not listed whole yet is shown as the cache kept it, beyond what its tree listed: radio
            // directories and feeds answer their child nodes at once and their entries over the network.
            if !pending.progress[index].whole()
                && !pending.progress[index].unsigned
                && !pending.consulted[index]
            {
                pending.consulted[index] = true;
                pending.kept[index] = self.kept_node(&asked, account.as_deref(), now);
            }
        }
        let ready = pending.progress.iter().all(Progress::ready);
        if !ready && waited < LISTING_WAIT {
            // A node whose sources that have not answered all have a listing in the cache is shown at once as the
            // cache kept it, and again when they answer (F-EXP-9, D117).
            let whole = (pending.progress.iter().zip(&pending.kept))
                .all(|(progress, kept)| progress.ready() || kept.is_some());
            if whole && !pending.shown {
                pending.shown = true;
                let (nodes, entries, released) =
                    self.joined(&pending.from, &pending.accounts, pending.shown_parts());
                self.step(Input::NodeListed {
                    surface,
                    node: pending.node.clone(),
                    nodes,
                    entries,
                    released,
                });
            }
            match pending.shown {
                true => {
                    let key = (surface, pending.node.clone());
                    self.renewing.insert(key, (pending, waited));
                }
                false => {
                    self.listing_nodes.insert(surface, (pending, waited));
                    // Not there at once, nor kept by the cache: the core marks the key busy while it is waited for
                    // (ADR 0038).
                    if waited.is_zero() {
                        self.step(Input::ListAwaited { surface });
                    }
                }
            }
            return;
        }
        let mut fresh = false;
        // Whether what was shown as the cache kept it is to be taken back.
        let mut withdrawn = false;
        for index in 0..pending.from.len() {
            let asked = &pending.from[index];
            let account = pending.accounts.get(&pending.from[index].source).cloned();
            let progress = &mut pending.progress[index];
            fresh |= progress.answered;
            let reason = match (&progress.failed, progress.ready()) {
                (Some(reason), _) => reason.clone(),
                (None, true) => continue,
                (None, false) => {
                    // What did not come in time is given up, and what came before it is shown.
                    let reason = format!("it did not answer within {} s", LISTING_WAIT.as_secs());
                    progress.failed = Some(reason.clone());
                    reason
                }
            };
            let what = match &asked.node {
                Some(key) => format!("the node '{key}'"),
                None => "the roots".to_owned(),
            };
            // A source out of reach, or one that did not answer in time, is shown as the cache kept it (NF-OFF-3);
            // not one that says the account needs a sign-in, whose tree is not shown to whoever holds the device.
            if progress.unsigned {
                pending.consulted[index] = true;
                withdrawn |= pending.kept[index].take().is_some();
            }
            if !pending.consulted[index] {
                pending.consulted[index] = true;
                pending.kept[index] = self.kept_node(asked, account.as_deref(), now);
            }
            let shown_as = match (progress.answered, &pending.kept[index]) {
                (false, Some(_)) => "; it is shown as the cache kept it",
                (true, Some(_)) => "; what it did not list is shown as the cache kept it",
                (_, None) => "",
            };
            self.log.push(format!(
                "the tree of source '{}' did not list {what}: {reason}{shown_as}",
                asked.source
            ));
        }
        let parts = pending.shown_parts();
        let listed_any = parts.iter().any(Option::is_some);
        // A node shown as the cache kept it is shown again only with what its sources answered since.
        if pending.shown && !fresh && !withdrawn {
            return;
        }
        let (nodes, entries, released) = self.joined(&pending.from, &pending.accounts, parts);
        let node = pending.node.clone();
        // Kept before the core is told, so that a surface the node is shown on near its end asks the next page.
        if listed_any && pending.progress.iter().any(Progress::more) {
            let further = Further {
                pending,
                wanted: false,
            };
            self.store_further((surface, node.clone()), further);
        }
        match listed_any {
            true => self.step(Input::NodeListed {
                surface,
                node: node.clone(),
                nodes,
                entries,
                released,
            }),
            false => self.step(Input::NodeNotListed {
                surface,
                node: node.clone(),
            }),
        }
    }

    /// Keeps a node shown whose trees have more to list; its next page is wanted at once if a surface came near it.
    fn store_further(&mut self, key: (SurfaceId, NodeAt), mut further: Further) {
        further.wanted |= self.ahead.remove(&key);
        self.further.insert(key, further);
    }

    /// The next page of a node shown on `surface` whose trees have more to list: asked of each that has, and the node
    /// shown again with what came (E3). One whose source answers `timeout` is asked again as time goes by.
    fn list_further(&mut self, surface: SurfaceId, node: NodeAt) {
        // The node may have been opened on another surface of the station, which shares its screens.
        let station = self.core.station_of_surface(surface).cloned();
        let core = &self.core;
        let opened = (self.further.keys())
            .find(|(opener, at)| {
                *at == node
                    && (*opener == surface
                        || (station.is_some()
                            && core.station_of_surface(*opener) == station.as_ref()))
            })
            .map(|(opener, _)| *opener);
        let Some(opener) = opened else {
            if self.core.keeps_node(surface, &node) {
                self.ahead.insert((surface, node));
            }
            return;
        };
        let key = (opener, node);
        let Some(mut further) = self.further.remove(&key) else {
            return;
        };
        let surface = opener;
        if !self.core.keeps_node(surface, &key.1) {
            return;
        }
        let now = wall();
        let pending = &mut further.pending;
        let (mut grew, mut waiting) = (false, false);
        for index in 0..pending.from.len() {
            let asked = pending.from[index].clone();
            let account = pending.accounts.get(&pending.from[index].source).cloned();
            let progress = &mut pending.progress[index];
            if !progress.more() {
                continue;
            }
            let mut said = Vec::new();
            let paged = match self.sources.get_mut(&asked.source) {
                Some(instance) => page(
                    instance,
                    asked.node.as_deref(),
                    account.as_deref(),
                    progress,
                    &mut said,
                ),
                None => Err(Listing::Failed(format!(
                    "there is no source '{}' any more",
                    asked.source
                ))),
            };
            (self.log).extend(
                said.into_iter()
                    .map(|line| format!("source '{}', {line}", asked.source)),
            );
            match paged {
                Ok(()) => {
                    grew = true;
                    let progress = &pending.progress[index];
                    self.keep_node(&asked, account.as_deref(), progress, now);
                }
                Err(Listing::Wait) => waiting = true,
                Err(Listing::Failed(reason)) => {
                    let what = match &asked.node {
                        Some(key) => format!("the node '{key}'"),
                        None => "the roots".to_owned(),
                    };
                    self.log.push(format!(
                        "the tree of source '{}' did not list more of {what}: {reason}",
                        asked.source
                    ));
                    progress.failed = Some(reason);
                }
            }
        }
        let listed =
            grew.then(|| self.joined(&pending.from, &pending.accounts, pending.shown_parts()));
        // Kept before the core is told, so that a surface still near the end asks the page after.
        if further.pending.progress.iter().any(Progress::more) {
            further.wanted = waiting;
            self.store_further(key.clone(), further);
        }
        if let Some((nodes, entries, released)) = listed {
            self.step(Input::NodeListed {
                surface,
                node: key.1,
                nodes,
                entries,
                released,
            });
        }
    }

    /// Searches a node of a tree by letters for a press on `surface` (F-EXP-4): without prefixes, each node `from` is
    /// listed whole, page by page within its source's budget (D118); with them, each tree is asked what it finds for each
    /// prefix, and one that does not search answers that it found nothing and not whole, so that the core narrows what
    /// it listed before. What a tree has not
    /// answered after [`LISTING_WAIT`] is given up, and what the cache kept of the node is given in its place
    /// (NF-OFF-3); the answer then says that it is not whole.
    fn search_node(&mut self, surface: SurfaceId, mut pending: PendingSearch, waited: Duration) {
        self.searching_nodes.remove(&surface);
        self.forget_entries();
        let now = wall();
        for index in 0..pending.from.len() {
            let asked = pending.from[index].clone();
            let account = pending.accounts.get(&pending.from[index].source).cloned();
            let mut said = Vec::new();
            if let Some(found) = &mut pending.found[index] {
                let searched = match self.sources.get_mut(&asked.source) {
                    Some(instance) => prefixed(
                        instance,
                        asked.node.as_deref(),
                        account.as_deref(),
                        &pending.prefixes,
                        found,
                        &mut said,
                    ),
                    None => Err(Listing::Failed(format!(
                        "there is no source '{}' any more",
                        asked.source
                    ))),
                };
                match searched {
                    Ok(true) | Err(Listing::Wait) => {}
                    // A tree that does not search finds nothing that was not listed: the core narrows what it has,
                    // and the node is not listed again for each letter.
                    Ok(false) => {
                        for prefix in found.iter_mut() {
                            prefix.done = true;
                            prefix.cut = true;
                        }
                    }
                    Err(Listing::Failed(reason)) => {
                        pending.found[index] = None;
                        pending.listings[index].failed = Some(reason);
                    }
                }
            }
            if pending.found[index].is_none() {
                let progress = &mut pending.listings[index];
                let mut grew = false;
                while progress.more() {
                    let paged = match self.sources.get_mut(&asked.source) {
                        Some(instance) => page(
                            instance,
                            asked.node.as_deref(),
                            account.as_deref(),
                            progress,
                            &mut said,
                        ),
                        None => Err(Listing::Failed(format!(
                            "there is no source '{}' any more",
                            asked.source
                        ))),
                    };
                    match paged {
                        Ok(()) => grew = true,
                        Err(Listing::Wait) => break,
                        Err(Listing::Failed(reason)) => progress.failed = Some(reason),
                    }
                }
                if grew {
                    let progress = &pending.listings[index];
                    self.keep_node(&asked, account.as_deref(), progress, now);
                }
            }
            (self.log).extend(
                said.into_iter()
                    .map(|line| format!("source '{}', {line}", asked.source)),
            );
        }
        let done = (0..pending.from.len()).all(|index| match &pending.found[index] {
            Some(found) => found.iter().all(|prefix| prefix.done),
            None => !pending.listings[index].more(),
        });
        if !done && waited < LISTING_WAIT {
            self.searching_nodes.insert(surface, (pending, waited));
            return;
        }
        let mut whole = true;
        let mut parts = Vec::new();
        for index in 0..pending.from.len() {
            let asked = &pending.from[index];
            let account = pending.accounts.get(&pending.from[index].source).cloned();
            let progress = &pending.listings[index];
            let part = match &pending.found[index] {
                Some(found) => {
                    whole &= found.iter().all(|prefix| prefix.done && !prefix.cut);
                    if !found.iter().all(|prefix| prefix.done) {
                        let key = asked.node.as_deref().unwrap_or_default();
                        self.log.push(format!(
                            "the tree of source '{}' did not search the node '{key}' for {} within {} s; \
                             what it found so far is shown, and what was listed",
                            asked.source,
                            (pending.prefixes.iter().map(|prefix| format!("'{prefix}'")))
                                .collect::<Vec<_>>()
                                .join(", "),
                            LISTING_WAIT.as_secs()
                        ));
                    }
                    let mut entries: Vec<Listed> = Vec::new();
                    for prefix in found {
                        let fresh = (prefix.entries.iter()).filter(|entry| {
                            !entries.iter().any(|taken| taken.item.id == entry.item.id)
                        });
                        let fresh: Vec<Listed> = fresh.cloned().collect();
                        entries.extend(fresh);
                    }
                    Some((Vec::new(), entries))
                }
                None if progress.whole() => {
                    whole &= progress.complete();
                    Some((progress.nodes.clone(), progress.entries.clone()))
                }
                None => {
                    whole = false;
                    let reason = (progress.failed.clone()).unwrap_or_else(|| {
                        format!("it did not answer within {} s", LISTING_WAIT.as_secs())
                    });
                    let what = match &asked.node {
                        Some(key) => format!("the node '{key}'"),
                        None => "the roots".to_owned(),
                    };
                    // What the cache kept stands for what the tree did not list, where it holds more.
                    let kept = self.kept_node(asked, account.as_deref(), now);
                    let listed = progress.nodes.len() + progress.entries.len();
                    let (part, shown_as) = match kept {
                        Some((nodes, entries)) if nodes.len() + entries.len() > listed => (
                            Some((nodes, entries)),
                            "; it is searched as the cache kept it",
                        ),
                        _ if progress.answered => {
                            (Some((progress.nodes.clone(), progress.entries.clone())), "")
                        }
                        _ => (None, ""),
                    };
                    self.log.push(format!(
                        "the tree of source '{}' did not list {what} for a search: {reason}{shown_as}",
                        asked.source
                    ));
                    part
                }
            };
            parts.push(part);
        }
        let answered = parts.iter().any(Option::is_some);
        let (nodes, entries, released) = self.joined(&pending.from, &pending.accounts, parts);
        let node = pending.node;
        match answered {
            true => self.step(Input::NodeSearched {
                surface,
                node,
                prefixes: pending.prefixes,
                nodes,
                entries,
                released,
                whole,
            }),
            false => self.step(Input::NodeNotSearched {
                surface,
                node,
                prefixes: pending.prefixes,
            }),
        }
    }

    /// What the nodes `from` listed, joined: each entry once, at the first node that listed it, as the core shows it.
    fn joined(
        &mut self,
        from: &[NodeAt],
        accounts: &BTreeMap<ConfigKey, String>,
        parts: Vec<Option<Below>>,
    ) -> (Vec<TreeNode>, Vec<Item>, BTreeMap<ItemId, i64>) {
        let (mut nodes, mut entries, mut released) = (Vec::new(), Vec::new(), BTreeMap::new());
        let mut taken = BTreeSet::new();
        for (asked, part) in from.iter().zip(parts) {
            let Some((below, mut listed)) = part else {
                continue;
            };
            listed.retain(|entry| taken.insert(entry.item.id));
            let account = accounts.get(&asked.source).map(String::as_str);
            let (listed, dated) = self.take_entries(&asked.source, account, listed);
            nodes.extend(below);
            entries.extend(listed);
            released.extend(dated);
        }
        (nodes, entries, released)
    }

    /// The account a source is asked for (contract 0.11, F-SRC-10): the one that `core.account.<source>` names for the
    /// profile that is active where `surface` is, when the call is made for what that surface shows, and otherwise for
    /// nobody in particular; for `item`, when the call is about one. None for a source that the configuration gives
    /// no accounts.
    fn account_for(
        &self,
        source: &ConfigKey,
        surface: Option<SurfaceId>,
        item: Option<ItemId>,
    ) -> Option<String> {
        let written = self.config.sources.get(source)?;
        if written.accounts.is_empty() {
            return None;
        }
        (self.core.account(source, surface, item)).map(|account| account.to_string())
    }

    /// The account each source of the nodes `from` is asked for, for what `surface` shows; of those with accounts.
    fn accounts_for(&self, surface: SurfaceId, from: &[NodeAt]) -> BTreeMap<ConfigKey, String> {
        (from.iter())
            .filter_map(|at| {
                let account = self.account_for(&at.source, Some(surface), None)?;
                Some((at.source.clone(), account))
            })
            .collect()
    }

    /// What the cache kept of what a node of a source's tree listed for `account`, if the node has a cache and it
    /// holds it.
    fn kept_node(&self, node: &NodeAt, account: Option<&str>, now: SystemTime) -> Option<Below> {
        (self.cache.as_ref())?.node(&node.source, node.node.as_deref(), account, now)
    }

    /// Keeps what a node of a source's tree listed for `account` so far in the node's cache, if it has one, followed while it has more
    /// to list by what the cache held beyond it; never what a failure cut short. A failure to write is said once, as
    /// for an item.
    fn keep_node(
        &mut self,
        node: &NodeAt,
        account: Option<&str>,
        progress: &Progress,
        now: SystemTime,
    ) {
        let Some(cache) = &self.cache else {
            return;
        };
        // A listing cut short by a failure is not kept: what the cache holds may be all of it. Nor is one with an
        // entry whose forms its source could not give.
        if progress.failed.is_some() || progress.lacking {
            return;
        }
        let (source, key) = (&node.source, node.node.as_deref());
        let (mut nodes, mut entries) = (progress.nodes.clone(), progress.entries.clone());
        // What is not listed yet keeps what the cache held beyond what was, so that a first page takes the place of
        // the head of a longer listing and not of all of it.
        let listed = (nodes.len(), entries.len());
        if progress.more()
            && let Some((kept_nodes, kept_entries)) = cache.node(source, key, account, now)
        {
            let known: BTreeSet<String> = nodes.iter().map(|node| node.key.clone()).collect();
            nodes.extend(
                kept_nodes
                    .into_iter()
                    .filter(|node| !known.contains(&node.key)),
            );
            let known: BTreeSet<ItemId> = entries.iter().map(|entry| entry.item.id).collect();
            entries.extend(
                kept_entries
                    .into_iter()
                    .filter(|entry| !known.contains(&entry.item.id)),
            );
        }
        // What the cache held beyond what was listed is as old as it was.
        let with_kept = (nodes.len(), entries.len()) != listed;
        if let Err(error) = cache.keep_node(source, key, account, &nodes, &entries, with_kept, now)
            && cache.first_failure()
        {
            self.log.push(error);
        }
    }

    /// A series as the household sees it, with its list after the corrections; nothing for a series the
    /// configuration does not have.
    pub fn series(&self, key: &ConfigKey) -> Option<jukelet_core::series::Series> {
        self.core.series(key)
    }

    /// Lists the tracks of the albums of the artist of `item`, which plays on `output` for `profile` (`core.next:
    /// artist`), with the account the profile hears the item with, and gives them to the core as what plays after
    /// it. A source that answers `timeout` is asked again as time goes by, for [`ARTIST_WAIT`]; what it could not list
    /// is said in the log, and the item plays alone.
    fn list_artist(
        &mut self,
        output: ConfigKey,
        profile: ConfigKey,
        mode: Option<ConfigKey>,
        item: ItemId,
        of: Option<ItemId>,
        waited: Duration,
    ) {
        self.listing_artists.remove(&(output.clone(), item));
        // The artist a press named is asked for itself, and else the item, whose artist its source names.
        let asked = of.unwrap_or(item);
        let at = self
            .placed_at(asked)
            .or_else(|| self.entries_at.get(&asked).cloned());
        let title = self.titles.get(&asked).cloned().unwrap_or_default();
        let Some((source, external)) = at else {
            self.log.push(format!(
                "the node does not know where '{title}' is at its source any more; its artist's albums do not \
                 follow it"
            ));
            return;
        };
        let account = (self.core)
            .account_of_profile(&source, &profile, mode.as_ref(), item)
            .map(|account| account.to_string());
        let mut said = Vec::new();
        let listed = match self.sources.get_mut(&source) {
            Some(instance) => {
                artist_albums(instance, &external, account.as_deref(), &mut said, false)
            }
            None => Err(Listing::Failed(format!(
                "there is no source '{source}' any more"
            ))),
        };
        (self.log).extend(
            said.into_iter()
                .map(|line| format!("source '{source}', {line}")),
        );
        let why = match listed {
            Err(Listing::Wait) if waited < ARTIST_WAIT => {
                let awaited = ArtistAwaited {
                    profile,
                    mode,
                    of,
                    waited,
                };
                self.listing_artists.insert((output, item), awaited);
                return;
            }
            Err(Listing::Wait) => format!("it did not answer within {} s", ARTIST_WAIT.as_secs()),
            Err(Listing::Failed(reason)) => reason,
            Ok(None) => "it names no artist that the item is of".into(),
            Ok(Some(listed)) => {
                let mut entries = Vec::with_capacity(listed.len());
                for entry in listed {
                    self.titles.insert(entry.item.id, entry.item.title.clone());
                    self.entries_at
                        .insert(entry.item.id, (source.clone(), entry.external));
                    self.note_listed_for(entry.item.id, account.as_deref());
                    entries.push(entry.item);
                }
                self.step(Input::ArtistListed {
                    output,
                    item,
                    entries,
                });
                return;
            }
        };
        self.log.push(format!(
            "source '{source}' did not list the albums of the artist of '{title}': {why}; it plays alone"
        ));
    }

    /// Lists the container of a series' recipe and its seasons (D64) and gives the core what the source says, with
    /// the time of the node's clock. A source that answers `timeout` is asked again as time goes by, for
    /// [`LISTING_WAIT`]; one that cannot list it is said in the log, and the series plays from the list it kept.
    fn list_series(&mut self, series: ConfigKey, waited: Duration) {
        self.listing_series.remove(&series);
        let Some(setup) = self.core.series_setup(&series).cloned() else {
            return;
        };
        let from = &setup.from;
        let mut said = Vec::new();
        let source = from.source.clone();
        // A series is the household's: its container is listed as the configuration says for nobody in particular.
        let account = self.account_for(&source, None, Some(from.id));
        let listed = match self.sources.get_mut(&from.source) {
            Some(instance) => seasons(instance, from, account.as_deref(), &setup.name, &mut said),
            None => Err(Listing::Failed(format!(
                "there is no source '{}' any more",
                from.source
            ))),
        };
        // What the source said is logged whether or not its answer came: an answer asked for again may not say it.
        (self.log).extend(
            said.into_iter()
                .map(|line| format!("source '{source}', {line}")),
        );
        let listed = match listed {
            Err(Listing::Wait) if waited < LISTING_WAIT => {
                self.listing_series.insert(series, waited);
                return;
            }
            Err(Listing::Wait) => Err(format!(
                "it did not answer within {} s",
                LISTING_WAIT.as_secs()
            )),
            Err(Listing::Failed(reason)) => Err(reason),
            Ok(listed) => Ok(listed),
        };
        match listed {
            Ok((seasons, at)) => {
                for season in &seasons {
                    for entry in &season.entries {
                        self.titles.insert(entry.item.id, entry.item.title.clone());
                    }
                }
                for (item, external) in at {
                    self.entries_at.insert(item, (source.clone(), external));
                    self.note_listed_for(item, account.as_deref());
                }
                let at = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs() as i64);
                self.step(Input::SeriesListed {
                    series,
                    at,
                    seasons,
                });
            }
            Err(reason) => {
                self.log.push(format!(
                    "source '{source}' did not list the series '{series}': {reason}; it plays from the list kept"
                ));
                self.step(Input::SeriesNotListed { series });
            }
        }
    }

    /// Forgets what the tree of a source listed for an account, in the cache and of the nodes shown that have more
    /// to list: the account was signed out, or someone signed in for it.
    fn forget_listings_of(&mut self, source: &ConfigKey, account: &str) {
        if let Some(cache) = &self.cache {
            cache.forget_account(source, account);
        }
        let of_the_account = |pending: &PendingNode| {
            pending.accounts.get(source).map(String::as_str) == Some(account)
        };
        self.further
            .retain(|_, further| !of_the_account(&further.pending));
        self.renewing
            .retain(|_, (pending, _)| !of_the_account(pending));
        self.forget_browsing(of_the_account);
        self.forget_seen(source, |accounts| {
            accounts.get(source).map(String::as_str) == Some(account)
        });
        // A listing under way read what the cache kept before it was forgotten: it goes on without it. A search
        // by letters reads nothing from the cache.
        for (pending, _) in self.listing_nodes.values_mut() {
            if of_the_account(pending) {
                pending.kept.iter_mut().for_each(|kept| *kept = None);
            }
        }
    }

    /// Keeps the account an entry was listed for, for what is asked of its source about it later; nothing for one
    /// listed for no account.
    fn note_listed_for(&mut self, item: ItemId, account: Option<&str>) {
        match account {
            Some(account) => self.listed_for.insert(item, account.to_owned()),
            None => self.listed_for.remove(&item),
        };
    }

    /// Forgets where the entries are that the core no longer knows, as it forgets the lists no surface comes back to,
    /// and their titles, unless they are items of the configuration too.
    fn forget_entries(&mut self) {
        let core = &self.core;
        let gone: Vec<ItemId> = (self.entries_at.keys())
            .filter(|item| !core.knows(**item))
            .copied()
            .collect();
        for item in gone {
            self.entries_at.remove(&item);
            self.listed_for.remove(&item);
            if !self.placed.contains_key(&item) {
                self.artwork_urls.remove(&item);
                self.artwork_refused.remove(&item);
                self.titles.remove(&item);
            }
        }
    }

    /// Keeps the writes that wait in one batch: those of the interaction records (ADR 0017). A store that does not take
    /// them loses them, as a power cut within [`SOON`] would, and the log says so once until a batch is kept; the core is
    /// not told, as it waits for none of them.
    pub(super) fn keep_soon(&mut self) {
        let writes = std::mem::take(&mut self.soon);
        if writes.is_empty() {
            return;
        }
        let records = writes.len();
        match self.store.apply(writes) {
            Ok(_) => self.soon_lost = false,
            Err(error) => {
                if !std::mem::replace(&mut self.soon_lost, true) {
                    self.log.push(format!(
                        "{records} interaction records were not kept: {error}; they are lost, and so are the \
                         statistics of what they say"
                    ));
                }
            }
        }
    }

    /// Applies the core's writes to the store; a store that does not take them is said in the log, and its reason is
    /// added to `failed` for the core with the writes, so that the core knows which of its writes were lost.
    fn keep(&mut self, batch: Vec<jukelet_core::storage::Write>, failed: &mut Vec<NotKept>) {
        // The journals of the appends, in their order, which is that of the positions the store gives back.
        let appended: Vec<bool> = (batch.iter())
            .filter_map(|write| match write {
                jukelet_core::storage::Write::Append { journal, .. } => {
                    Some(journal == jukelet_core::rule_log::JOURNAL)
                }
                _ => None,
            })
            .collect();
        // A copy for the core, should the store not take them: a batch is a few small writes.
        let writes = batch.clone();
        match self.store.apply(batch) {
            // The rule log is kept as the journal of blocked interactions is (D104).
            Ok(positions) => {
                let last = (appended.into_iter().zip(positions))
                    .filter_map(|(rules, position)| rules.then_some(position))
                    .max();
                if let Some(last) = last {
                    let (at, _) = self.stamp();
                    self.trim(jukelet_core::rule_log::JOURNAL, last, at);
                }
            }
            Err(error) => {
                self.log.push(format!(
                    "the node's state was not kept: {error}; what the step changed is lost if the node stops"
                ));
                failed.push((error.to_string(), writes));
            }
        }
    }

    /// The time of the time service and its confidence, for an entry of a journal (D104); before the node has read a
    /// clock, the system's time, with no confidence.
    fn stamp(&self) -> (u64, Option<jukelet_core::time::Confidence>) {
        match self.core.now() {
            Some(now) => (now.unix_ms, Some(now.confidence)),
            None => {
                let at = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_millis() as u64);
                (at, None)
            }
        }
    }

    /// Gives the core the node's identifier (F-NODE-3, ADR 0020), which the store keeps in [`NODE`]: made at random at
    /// the first start and kept from then on. One that cannot be read is replaced by a new one; when the store cannot
    /// be read or written, the node takes one for this run. The log says each of these.
    fn identify(&mut self) {
        let node = match self.store.get(NODE, IDENTIFIER) {
            // Zero is no node's: the core's identifiers carry it before the node is named.
            Ok(Some(value)) => match serde_json::from_slice::<NodeId>(&value) {
                Ok(node) if node != NodeId::default() => Some(node),
                _ => {
                    self.log.push(
                        "the node's identifier could not be read; the node takes a new one".into(),
                    );
                    None
                }
            },
            Ok(None) => None,
            Err(error) => {
                self.log.push(format!(
                    "the node's identifier could not be read: {error}; the node takes one for this run"
                ));
                let node = self.new_identifier();
                self.step(Input::NodeIdentified { node });
                return;
            }
        };
        let node = node.unwrap_or_else(|| {
            let node = self.new_identifier();
            let kept = self.store.apply(vec![jukelet_core::storage::Write::Put {
                collection: NODE.into(),
                key: IDENTIFIER.into(),
                value: serde_json::to_vec(&node).expect("an identifier is written as JSON"),
            }]);
            if let Err(error) = kept {
                self.log.push(format!(
                    "the node's identifier could not be kept: {error}; it serves this run only"
                ));
            }
            node
        });
        self.step(Input::NodeIdentified { node });
    }

    /// A new node identifier, drawn at random so that the nodes of a household differ ([`drawn_identifier`]).
    fn new_identifier(&mut self) -> NodeId {
        let (node, said) = drawn_identifier(getrandom::fill, wall());
        self.log.extend(said);
        node
    }

    /// Gives the core the records of each collection it keeps, as the store has them now.
    fn restore(&mut self, collections: &[&str]) {
        self.restoring = true;
        for collection in collections {
            match read_whole(&*self.store, collection) {
                Ok(records) => self.step(Input::Restored {
                    collection: (*collection).into(),
                    records,
                }),
                Err(error) => self.log.push(format!(
                    "the node's state '{collection}' could not be read: {error}; the node starts without it"
                )),
            }
        }
        self.restoring = false;
    }

    /// Takes up again the waits that the services of sources asked for before a restart and that are not over (D232):
    /// such a source is not asked anything, not even for a press, until the moment its service named, as the plugin
    /// that heard it is not there any more to say it again. The log says once which source is held and until when, by
    /// the household's clocks. A wait longer than the longest the node accepts from one answer, as a clock that went
    /// back gives, is cut to that; one that is over, or of a source that is gone or another plugin now, is forgotten.
    fn restore_waits(&mut self) {
        let records = match read_whole(&*self.store, SERVICE_WAITS) {
            Ok(records) => records,
            Err(error) => {
                self.log.push(format!(
                    "the waits services asked for could not be read: {error}; their sources are asked as if none had"
                ));
                return;
            }
        };
        let now = unix_seconds(wall());
        let mut forget = Vec::new();
        for record in records {
            let value = String::from_utf8_lossy(&record.value).into_owned();
            let parsed = (value.split_once(' '))
                .and_then(|(plugin, until)| Some((plugin.to_owned(), until.parse::<i64>().ok()?)));
            let source = (record.key.parse::<ConfigKey>().ok())
                .and_then(|key| Some((self.sources.get_mut(&key)?, key)));
            let (Some((plugin, until)), Some((source, key))) = (parsed, source) else {
                forget.push(record.key);
                continue;
            };
            if source.instance.plugin.as_str() != plugin || until <= now {
                forget.push(record.key);
                continue;
            }
            let left =
                Duration::from_secs(u64::try_from(until - now).unwrap_or(0)).min(LONGEST_WAIT);
            source.plugin.wait = source.plugin.wait.max(left);
            source.plugin.held = source.plugin.held.max(left);
            let until = now + i64::try_from(left.as_secs()).unwrap_or(0);
            self.log.push(format!(
                "source '{key}': its service asked before the restart to wait until {}; the source is not asked \
                 until then",
                self.zone.local_text(until)
            ));
            self.kept_waits.insert(key, until);
        }
        if !forget.is_empty() {
            let batch = (forget.into_iter())
                .map(|key| jukelet_core::storage::Write::Delete {
                    collection: SERVICE_WAITS.into(),
                    key,
                })
                .collect();
            if let Err(error) = self.store.apply(batch) {
                self.log.push(format!(
                    "the waits services asked for that are over could not be forgotten: {error}"
                ));
            }
        }
    }

    /// Keeps in the node's state when the wait each source's service asked for ends, as it begins or grows, and forgets
    /// it once it is over (D232), so that a restart within it does not ask the source again.
    fn keep_waits(&mut self) {
        let now = unix_seconds(wall());
        let mut batch = Vec::new();
        for (key, source) in &self.sources {
            let left = source.plugin.wait;
            if left.is_zero() {
                if self.kept_waits.remove(key).is_some() {
                    batch.push(jukelet_core::storage::Write::Delete {
                        collection: SERVICE_WAITS.into(),
                        key: key.to_string(),
                    });
                }
                continue;
            }
            let until = now
                + i64::try_from(left.as_secs() + u64::from(left.subsec_nanos() > 0)).unwrap_or(0);
            // Kept already, but for the time the node's clock and the machine's drift apart.
            if (self.kept_waits.get(key)).is_some_and(|kept| kept + 2 >= until) {
                continue;
            }
            self.kept_waits.insert(key.clone(), until);
            batch.push(jukelet_core::storage::Write::Put {
                collection: SERVICE_WAITS.into(),
                key: key.to_string(),
                value: format!("{} {until}", source.instance.plugin).into_bytes(),
            });
        }
        if !batch.is_empty()
            && let Err(error) = self.store.apply(batch)
        {
            self.log.push(format!(
                "the wait a service asked for could not be kept: {error}; a restart would ask its source again"
            ));
        }
    }

    /// Journals an interaction the station blocked, with the time service's time and its confidence and the station
    /// (D104), and keeps the journal as D83 of the plan of 0.2 says: every entry of the last [`KEPT_DAYS`] days, and
    /// older ones only while the journal has no more than [`KEPT_ENTRIES`] entries in all. An entry the store does not
    /// take is lost: it is said in the log and told to the core as every state not kept is, through `failed`; older
    /// entries that could not be dropped are said alone, since nothing is lost.
    fn journal_blocked(&mut self, station: ConfigKey, what: Blocking, failed: &mut Vec<NotKept>) {
        let (at, confidence) = self.stamp();
        self.journal_blocked_stamped(station, what, at, confidence, failed);
    }

    /// [`Node::journal_blocked`] at the time `at`, in milliseconds since 1970 in UTC, with no confidence.
    #[cfg(test)]
    fn journal_blocked_at(
        &mut self,
        station: ConfigKey,
        what: Blocking,
        at: u64,
        failed: &mut Vec<NotKept>,
    ) {
        self.journal_blocked_stamped(station, what, at, None, failed);
    }

    /// [`Node::journal_blocked`] at the time `at` with its confidence.
    fn journal_blocked_stamped(
        &mut self,
        station: ConfigKey,
        what: Blocking,
        at: u64,
        confidence: Option<jukelet_core::time::Confidence>,
        failed: &mut Vec<NotKept>,
    ) {
        let journaled = Journaled {
            at,
            confidence,
            station,
            what,
        };
        let entry = serde_json::to_vec(&journaled).expect("an entry is written as JSON");
        let appended = self.store.apply(vec![jukelet_core::storage::Write::Append {
            journal: BLOCKED.into(),
            entry,
        }]);
        match appended {
            Ok(positions) => {
                if let Some(&position) = positions.first() {
                    self.trim(BLOCKED, position, at);
                }
            }
            Err(error) => {
                self.log.push(format!(
                    "a blocked interaction was not journaled: {error}; it is lost"
                ));
                // A journal of the node's own: none of the core's writes was lost.
                failed.push((error.to_string(), Vec::new()));
            }
        }
    }

    /// Writes to the audit trail what `caller` did (ADR 0023): who, and what to what, never the content, with the time
    /// service's time and its confidence. The trail is kept as the journal of blocked interactions is: every entry of
    /// the last [`KEPT_DAYS`] days, and older ones only while it has no more than [`KEPT_ENTRIES`] entries in all.
    /// Returns the entry's position. An entry the store does not take is said in the log and told to the core, as
    /// every state not kept is, and nothing is returned: whoever made the change answers that the trail lacks it.
    #[must_use = "a change the trail could not record is answered as such"]
    pub(crate) fn audit(&mut self, caller: &Caller, what: Audited) -> Option<u64> {
        let (at, confidence) = self.stamp();
        self.audit_stamped(audit::who(caller), what, at, confidence, true)
    }

    /// [`Node::audit_saying`] for `who`, named without a caller.
    pub(crate) fn audit_by(
        &mut self,
        who: jukelet_api::audit::Who,
        what: Audited,
        say: bool,
    ) -> Option<u64> {
        let (at, confidence) = self.stamp();
        self.audit_stamped(who, what, at, confidence, say)
    }

    /// An entry of the audit trail of what `caller` did, as [`Node::audit`] writes it, for a batch that keeps it with
    /// the change it records, so that a change the trail does not take is not made; and the time it is stamped with,
    /// to keep the trail with once the batch is kept.
    pub(crate) fn audit_entry(
        &self,
        caller: &Caller,
        what: Audited,
    ) -> (jukelet_core::storage::Write, u64) {
        let (at, confidence) = self.stamp();
        let journaled = audit::Journaled {
            at,
            confidence,
            who: audit::who(caller),
            what,
        };
        let entry = serde_json::to_vec(&journaled).expect("an entry is written as JSON");
        let write = jukelet_core::storage::Write::Append {
            journal: audit::JOURNAL.into(),
            entry,
        };
        (write, at)
    }

    /// [`Node::audit`], saying a failure in the log and to the core only when `say`: for an entry tried again at each
    /// call until the trail takes it, whose failure is said once.
    pub(crate) fn audit_saying(
        &mut self,
        caller: &Caller,
        what: Audited,
        say: bool,
    ) -> Option<u64> {
        let (at, confidence) = self.stamp();
        self.audit_stamped(audit::who(caller), what, at, confidence, say)
    }

    /// [`Node::audit`] at the time `at`, in milliseconds since 1970 in UTC, with no confidence.
    #[cfg(test)]
    fn audit_at(&mut self, caller: &Caller, what: Audited, at: u64) -> Option<u64> {
        self.audit_stamped(audit::who(caller), what, at, None, true)
    }

    /// [`Node::audit`] at the time `at` with its confidence.
    fn audit_stamped(
        &mut self,
        who: jukelet_api::audit::Who,
        what: Audited,
        at: u64,
        confidence: Option<Confidence>,
        say: bool,
    ) -> Option<u64> {
        let journaled = audit::Journaled {
            at,
            confidence,
            who,
            what,
        };
        let entry = serde_json::to_vec(&journaled).expect("an entry is written as JSON");
        let appended = self.store.apply(vec![jukelet_core::storage::Write::Append {
            journal: audit::JOURNAL.into(),
            entry,
        }]);
        match appended {
            Ok(positions) => {
                let position = positions.first().copied();
                if let Some(position) = position {
                    self.trim(audit::JOURNAL, position, at);
                }
                position
            }
            Err(error) => {
                if say {
                    self.log.push(format!(
                        "an entry of the audit trail was not written: {error}"
                    ));
                    // A journal of the node's own: none of the core's writes was lost.
                    self.step(Input::StoreFailed {
                        reason: error.to_string(),
                        writes: Vec::new(),
                    });
                }
                None
            }
        }
    }

    /// Keeps a journal that the node keeps as D83 of the plan of 0.2 says, after an entry at `position` was written at
    /// `at`: every entry of the last [`KEPT_DAYS`] days, and older ones only while the journal has no more than
    /// [`KEPT_ENTRIES`] entries in all. Entries that could not be dropped are said in the log; nothing is lost.
    fn trim(&mut self, journal: &str, position: u64, at: u64) {
        // Entries before `over` are more than the journal keeps in all; of them, those older than the days kept go.
        let Some(over) = position.checked_sub(KEPT_ENTRIES - 1) else {
            return;
        };
        // A clock that has not been set, as on a board without one before it reaches a time server, keeps no day:
        // the thousand alone holds (found by the review of D83).
        let since = match at >= CLOCK_SET {
            true => at - KEPT_DAYS * 24 * 60 * 60 * 1000,
            false => u64::MAX,
        };
        let dropped = self
            .kept_before(journal, over, since, at)
            .and_then(|before| match before {
                Some(before) => (self.store)
                    .apply(vec![jukelet_core::storage::Write::Truncate {
                        journal: journal.into(),
                        before,
                    }])
                    .map(drop),
                None => Ok(()),
            });
        if let Err(error) = dropped {
            let what = match journal {
                BLOCKED => "blocked interactions",
                audit::JOURNAL => "entries of the audit trail",
                _ => "entries of the rule log",
            };
            self.log.push(format!(
                "the oldest {what} could not be dropped from the journal: {error}"
            ));
        }
    }

    /// The position before which a journal kept as D83 says drops its entries: the oldest entries before
    /// `over` that were written before `since`, the time in milliseconds since 1970. Entries are journaled in time
    /// order, so the first that is not that old ends them. One that cannot be read is taken as old, and so is one
    /// written after `now`, by a clock that was ahead, which would otherwise keep every entry behind it for as long
    /// (found by the review of D83). Nothing when no entry is to be dropped.
    fn kept_before(
        &self,
        journal: &str,
        over: u64,
        since: u64,
        now: u64,
    ) -> Result<Option<u64>, StoreError> {
        let mut from = 1;
        let mut before = None;
        // The first entry alone first: in a journal that has nothing to drop, as is usual once it is full of recent
        // entries, one entry is all a step that appends to it reads.
        let mut page = 1;
        loop {
            let entries = self.store.read(journal, from, page)?;
            page = SCAN;
            let Some(last) = entries.last().map(|entry| entry.position) else {
                return Ok(before);
            };
            for entry in entries {
                let recent = serde_json::from_slice::<Stamped>(&entry.entry)
                    .is_ok_and(|stamped| stamped.at.is_some_and(|at| (since..=now).contains(&at)));
                if entry.position >= over || recent {
                    return Ok(before);
                }
                before = Some(entry.position + 1);
            }
            from = last + 1;
        }
    }

    /// The station whose surface `surface` is, for how its tiles are drawn and sent: the configuration's first for one
    /// the node does not know, which draws nothing that is kept.
    fn station_shown_on(&self, surface: SurfaceId) -> &Station {
        let key = (self.surfaces.values())
            .find(|instance| instance.devices.values().any(|(id, _)| *id == surface))
            .map(|instance| &instance.station);
        (self.config.stations.iter())
            .find(|station| Some(&station.key) == key)
            .unwrap_or(&self.config.stations[0])
    }

    /// The name of the device a surface is, as the API names it, while it is attached.
    pub(crate) fn surface_name(&self, surface: SurfaceId) -> Option<String> {
        (self.surfaces.values())
            .flat_map(|instance| instance.devices.iter())
            .find_map(|(name, (id, _))| (*id == surface).then(|| name.clone()))
    }

    /// Asks an output plugin for its devices and tells the core which came and which went.
    fn refresh_output(&mut self, index: usize) {
        // An instance that the configuration no longer has may still have had something to report.
        let Some(instance) = self.outputs.get_mut(&index) else {
            return;
        };
        // An instance that failed has no devices until it is made anew.
        if instance.plugin.failed() {
            return;
        }
        let devices = match instance.plugin.devices() {
            Ok(devices) => devices,
            Err(error) => {
                return self.log.push(format!(
                    "output '{}' cannot list its devices: {error:?}",
                    instance.key
                ));
            }
        };
        let mut inputs = Vec::new();
        let mut present = BTreeMap::new();
        let mut declared = BTreeMap::new();
        let mut names = BTreeMap::new();
        let mut with_volume = BTreeSet::new();
        for device in devices {
            let Some(key) = output_key(&instance.key, &device.id) else {
                self.log.push(format!(
                    "output '{}': the device '{}' cannot be named and is not used; a device identifier is a \
                     lower-case key for now",
                    instance.key, device.id
                ));
                continue;
            };
            let changed =
                (instance.declared.get(&device.id)).is_some_and(|before| *before != device.accepts);
            if changed || !instance.devices.contains_key(&device.id) {
                let declared = &device.accepts;
                let mut words = |list: &[String], what: &str| {
                    let (known, unknown) = words(list);
                    if !unknown.is_empty() {
                        self.log.push(format!(
                            "output '{}': the device '{}' declares {what} that are not names and are passed over: \
                             {}",
                            instance.key,
                            device.id,
                            unknown.join(", ")
                        ));
                    }
                    known
                };
                let accepts = Accepts {
                    services: words(&declared.services, "services"),
                    schemes: device
                        .accepts
                        .http_schemes
                        .iter()
                        .filter_map(|scheme| scheme_of(scheme))
                        .collect(),
                    local_files: device.accepts.local_files,
                    containers: words(&declared.containers, "containers"),
                    codecs: words(&declared.codecs, "codecs"),
                    own_accounts: words(&declared.own_accounts, "services of its own accounts"),
                };
                // A device that declares anew stays attached, with what it plays.
                inputs.push(match changed {
                    true => Input::OutputDeclared {
                        output: key.clone(),
                        accepts,
                    },
                    false => Input::OutputAttached {
                        output: key.clone(),
                        accepts,
                    },
                });
            }
            // How it makes announcements heard, said after it attached, and again with every look at its devices.
            inputs.push(Input::OutputAnnounces {
                output: key.clone(),
                strategies: jukelet_core::announce::Strategies {
                    native_overlay: device.announce.native_overlay,
                    duck: device.announce.duck,
                    pause_resume: device.announce.pause_resume,
                    when_silent: device.announce.when_silent,
                },
            });
            if device.volume {
                with_volume.insert(device.id.clone());
            }
            declared.insert(device.id.clone(), device.accepts);
            names.insert(device.id.clone(), device.name);
            present.insert(device.id, key);
        }
        for (id, key) in &instance.devices {
            if !present.contains_key(id) {
                inputs.push(Input::OutputDetached {
                    output: key.clone(),
                });
            }
        }
        // A device that attached and has a volume says it, so that the first press on a volume key knows it. One that
        // cannot say it now is said in the log, unless it is only not there yet, and says it when it changes.
        let attached: Vec<(String, ConfigKey)> = (inputs.iter())
            .filter_map(|input| match input {
                Input::OutputAttached { output, .. } => Some(output.clone()),
                _ => None,
            })
            .filter_map(|output| {
                let device = present.iter().find(|(_, key)| **key == output)?.0.clone();
                with_volume.contains(&device).then_some((device, output))
            })
            .collect();
        let mut volumes = Vec::new();
        for (device, output) in attached {
            match instance.plugin.volume(device) {
                Ok(percent) => volumes.push(Input::VolumeChanged { output, percent }),
                Err(PluginError::Unreachable(_)) => {}
                Err(error) => self.log.push(format!(
                    "the output '{output}' did not say its volume: {error:?}"
                )),
            }
        }
        let listed: Vec<String> = present.keys().cloned().collect();
        instance.devices = present;
        instance.declared = declared;
        instance.names = names;
        self.stop_what_was_left_playing(index, &listed);
        inputs
            .into_iter()
            .chain(volumes)
            .for_each(|input| self.step(input));
    }

    /// Attaches again, to the station whose surface it is now and under the name it has now, every device of the
    /// instances `placed` and every one that the core counts among another station's surfaces or none: those of a
    /// station that left the setup, as one that was renamed, and those the configuration moved to another station or
    /// place (found by the reviews of A5).
    fn attach_again(&mut self, placed: &[usize]) {
        let mut inputs = Vec::new();
        for (number, instance) in &self.surfaces {
            for (device, (surface, keys)) in &instance.devices {
                if self.core.station_of_surface(*surface) == Some(&instance.station)
                    && !placed.contains(number)
                {
                    continue;
                }
                if let Some(grid) = Grid::new(keys.rows, keys.columns) {
                    inputs.push(Input::SurfaceAttached {
                        surface: *surface,
                        grid,
                        name: format!("{}/{}", instance.place, device),
                        station: instance.station.clone(),
                    });
                }
            }
        }
        inputs.into_iter().for_each(|input| self.step(input));
    }

    /// Says in the log, once while it lasts, a name that devices of two surface instances have: each works in its own
    /// place, but the API reaches only one of them by that name (row A4).
    fn say_clashing_names(&mut self) {
        let mut seen = BTreeSet::new();
        let mut clashing = BTreeSet::new();
        for instance in self.surfaces.values() {
            for name in instance.devices.keys() {
                if !seen.insert(name) {
                    clashing.insert(name.clone());
                }
            }
        }
        for name in clashing.difference(&self.clashing) {
            self.log.push(format!(
                "two surfaces are named '{name}', and the API reaches only one of them by it; give one of them \
                 another name, a virtual surface with its setting 'id'"
            ));
        }
        self.clashing = clashing;
    }

    /// Asks a surface plugin for its devices and tells the core which came and which went.
    fn refresh_surface(&mut self, index: usize) {
        let Some(instance) = self.surfaces.get_mut(&index) else {
            return;
        };
        // An instance that failed has no devices until it is made anew.
        if instance.plugin.failed() {
            return;
        }
        let devices = match instance.plugin.devices() {
            Ok(devices) => devices,
            Err(error) => {
                return self
                    .log
                    .push(format!("a surface cannot list its devices: {error:?}"));
            }
        };
        let mut inputs = Vec::new();
        let mut forget = Vec::new();
        let mut present = BTreeMap::new();
        let mut names = BTreeMap::new();
        for device in devices {
            let known = instance.devices.get(&device.id).copied();
            let id = match known {
                Some((id, keys)) if keys == device.keys => id,
                // New, or back with another grid: the core lays the screen out again.
                known => {
                    let Some(grid) = Grid::new(device.keys.rows, device.keys.columns) else {
                        self.log.push(format!(
                            "the surface '{}' has no keys and is not used",
                            device.id
                        ));
                        continue;
                    };
                    let id = known.map_or(SurfaceId(self.next_surface), |(id, _)| id);
                    self.next_surface += u32::from(known.is_none());
                    // What its keys took was at the places of the old grid (found while building B5).
                    if known.is_some() {
                        forget.push(id);
                    }
                    // The core knows a surface that comes back by its name and shows it where it was.
                    inputs.push(Input::SurfaceAttached {
                        surface: id,
                        grid,
                        name: format!("{}/{}", instance.place, device.id),
                        station: instance.station.clone(),
                    });
                    id
                }
            };
            names.insert(device.id.clone(), device.name);
            present.insert(device.id, (id, device.keys));
        }
        for (id, (surface, _)) in &instance.devices {
            if !present.contains_key(id) {
                inputs.push(Input::SurfaceDetached { surface: *surface });
                // A device that comes back is a new surface; what this one showed is of no further use (found
                // by the review of B4).
                forget.push(*surface);
            }
        }
        instance.devices = present;
        instance.names = names;
        forget.into_iter().for_each(|surface| self.forget(surface));
        self.say_clashing_names();
        inputs.into_iter().for_each(|input| self.step(input));
    }

    /// Forgets what the node kept of a surface that is gone: what it showed and what its keys took.
    fn forget(&mut self, surface: SurfaceId) {
        self.screens.remove(&surface);
        self.sent.remove(&surface);
        self.taken.remove(&surface);
        self.undrawable.remove(&surface);
    }

    /// Shows a surface the tiles the core gave it, and asks the next page of a node it shows while the surface is one
    /// page short of the end of what was listed, so that it is there when the surface comes to it (E3).
    fn show_tiles(
        &mut self,
        surface: SurfaceId,
        screen: ScreenId,
        page: usize,
        pages: usize,
        tiles: Vec<Tile>,
    ) {
        let near_end = page + 2 >= pages;
        self.show(surface, &screen, page, pages, tiles);
        if let ScreenId::Tree(node) = screen
            && near_end
        {
            self.list_further(surface, node);
        }
    }

    /// Renders tiles and sends them to a surface, one per key. Every key is in what the API says the surface
    /// shows, at its place, also one whose tile cannot be rendered: a client that presses by position must press
    /// the key it sees (found by the review of A3). The device is sent only the images of keys that changed: a key
    /// whose image is the one it took last is left as it is (ADR 0022: surfaces receive only tiles whose hash
    /// changed), so that a change of one tile costs one image on a deck, where every image is a transfer of its own.
    fn show(
        &mut self,
        surface: SurfaceId,
        screen: &ScreenId,
        page: usize,
        pages: usize,
        tiles: Vec<Tile>,
    ) {
        let found = self.surfaces.values().find_map(|instance| {
            let device = instance.devices.iter().find(|(_, (id, _))| *id == surface);
            device.map(|(device, (_, keys))| (device.clone(), *keys))
        });
        let Some((device, keys)) = found else {
            return;
        };
        // Said once, and not at every change of what the surface would show (left by the review of B4).
        let refused = match (keys.image_width, keys.image_height) {
            (width, height) if width != height => {
                Some("has keys that are not square; tiles are square".to_owned())
            }
            (width, _) if width > LARGEST_KEY => Some(format!(
                "has keys of {width} pixels; no tile is drawn larger than {LARGEST_KEY}"
            )),
            _ => None,
        };
        if let Some(reason) = refused {
            if self.undrawable.insert(surface) {
                self.log
                    .push(format!("the surface '{device}' {reason}; it is not drawn"));
            }
            return;
        }
        let drawn: Vec<((Image, String), bool)> = (tiles.iter())
            .map(|tile| {
                let drawn = self.draw(
                    tile,
                    profile_of(self.station_shown_on(surface), keys.image_width),
                );
                (drawn, self.shows_as_given(tile))
            })
            .collect();
        let (shift, background) = (self.station_shown_on(surface).shift, self.theme.background);
        let plugin = self.surfaces.values_mut().find_map(|instance| {
            let ours = instance.devices.values().any(|(id, _)| *id == surface);
            ours.then_some(&mut instance.plugin)
        });
        let Some(plugin) = plugin else { return };
        let mut shown = Vec::with_capacity(tiles.len());
        let mut taken = self.taken.remove(&surface).unwrap_or_default();
        taken.resize(tiles.len(), None);
        let refused = self.core.refusal(surface);
        for (index, (tile, ((image, hash), given))) in tiles.iter().zip(drawn).enumerate() {
            let why =
                (refused.filter(|(key, _)| *key == index)).map(|(_, why)| api::key_refusal(why));
            shown.push(api::key(tile, hash.clone(), given, why));
            let sent = (hash, shift);
            if taken[index].as_ref() == Some(&sent) {
                continue;
            }
            let row = (index / usize::from(keys.columns)) as u8;
            let column = (index % usize::from(keys.columns)) as u8;
            let image = for_device(image, shift, background);
            taken[index] = match plugin.set_key_image(device.clone(), row, column, image) {
                Ok(()) => Some(sent),
                // The failure of the surface is said once, not for every key.
                Err(_) if plugin.failed() => None,
                Err(error) => {
                    self.log.push(format!(
                        "the surface '{device}' refused the image of key {row}, {column}: {error:?}"
                    ));
                    None
                }
            };
        }
        self.taken.insert(surface, taken);
        let name = self.core.screen_name(surface, screen);
        let screen = Shown {
            screen: screen.clone(),
            name: name.unwrap_or_default().to_owned(),
            rows: keys.rows,
            columns: keys.columns,
            page: page as u32,
            pages: pages as u32,
            keys: shown,
            long_press_ms: self.config.gestures.long_press_ms,
            double_press_ms: self.config.gestures.double_press_ms,
        };
        // A surface whose identifier is not a key cannot be named in the API; it still gets its tiles.
        if let Ok(named) = device.parse() {
            self.changes.push(stream::Event::SurfaceChanged {
                surface: named,
                screen: screen.clone(),
            });
        }
        self.screens.insert(surface, screen);
        // Kept, so that a picture that arrives later is drawn on the keys that show it.
        self.sent.insert(surface, tiles);
    }

    /// Takes where the artwork of items described now is: an item whose source gives no address any more has none.
    fn learn_artwork_urls(&mut self, urls: BTreeMap<ItemId, Option<String>>) {
        for (item, url) in urls {
            let before = match url {
                Some(url) => self.artwork_urls.insert(item, url),
                None => self.artwork_urls.remove(&item),
            };
            // Artwork that could not be had is asked for again when its source now says another way to have it. An item
            // is described again as its lifetime ends, so a description that is the same changes nothing.
            if before.as_ref() != self.artwork_urls.get(&item) {
                self.artwork_refused.remove(&item);
                self.pictures.renew(item);
            }
        }
    }

    /// Asks the image service for the artwork of the items whose tiles were drawn without it, at most `most` at once:
    /// the rest are asked at the next pump or tick, so that the sources that hand their pictures over, which the
    /// node asks on its own thread as it asks them everything, do not hold up a press for a whole screen.
    fn fetch_artwork(&mut self, most: usize) {
        let wanted: Vec<ItemId> = self.wanted_artwork.iter().take(most).copied().collect();
        for item in wanted {
            self.wanted_artwork.remove(&item);
            self.ask_artwork(item);
        }
    }

    /// Asks the image service for the artwork of an item, unless it knows it: from the address its source gave, or
    /// as its source hands it over, or from the cache alone when the source cannot give it now.
    fn ask_artwork(&mut self, item: ItemId) {
        if self.pictures.knows(&ImageRef::Artwork(item)) {
            return;
        }
        let origin = match self.artwork_urls.get(&item) {
            // While the internet is away the cache alone gives what is on it, so that its fetches do not wait in vain;
            // what is on the local network is fetched.
            Some(url) if !self.told.internet && address_needs_internet(url) => {
                Had::Kept("the internet is away")
            }
            // An item shown as the cache kept it has not been described by its source since the node started, so the
            // node does not know whether the source hands its picture over: the cache gives it until the source
            // describes the item (found by the review of A3's artwork). Its source is not asked for it while the
            // lifetime it gave is not over (D230), and the node takes such an item from the cache only with its
            // picture.
            None if self.from_cache.contains(&item) => {
                Had::Kept("its source has not described it since the node started")
            }
            // Kept, in this run or a run before, as its source handed it over less than the cache's life ago: its
            // source is not asked again for it (found by the review of A3's artwork; D230).
            None if (self.cache.as_ref())
                .is_some_and(|cache| cache.has_artwork_from(item, None)) =>
            {
                Had::Kept("the cache has it")
            }
            Some(url) => Had::Url(url.clone()),
            None => {
                let placed = self.placed_at(item);
                // An entry that was listed is asked for with the account it was listed for, which has it: it may
                // be of that account's own library, which the household's account cannot read.
                let listed_for = match placed {
                    Some(_) => None,
                    None => self.listed_for.get(&item).cloned(),
                };
                let at = placed.or_else(|| self.entries_at.get(&item).cloned());
                let handed = at.and_then(|(source, external)| {
                    // A picture is the same whoever asks, as what an item is: an item of the screens is asked for
                    // as it is described.
                    let account = listed_for.or_else(|| {
                        account_to_describe(&self.config, &self.accounts, &source, item).0
                    });
                    let instance = self.sources.get_mut(&source)?;
                    match instance.plugin.artwork(external.clone(), account) {
                        Ok(picture) => {
                            self.artwork_refused.remove(&item);
                            Some(picture.bytes)
                        }
                        // Said when it is not the source being away, whose tiles say so.
                        // Nor when its service asks to wait, which the log said when the wait began.
                        Err(
                            PluginError::Unreachable(_)
                            | PluginError::Timeout
                            | PluginError::RateLimited(_),
                        ) => None,
                        // Asked again after the image service's wait, as any failure: a source that throttles or wants
                        // to be authorised gives it later (found by the review of A3's artwork).
                        Err(error) => {
                            // Said once, not each time the artwork is asked for again.
                            let line = format!(
                                "source '{source}' did not give the artwork of '{external}' ({error:?})"
                            );
                            if self.artwork_refused.get(&item) != Some(&line) {
                                self.log.push(line.clone());
                                self.artwork_refused.insert(item, line);
                            }
                            None
                        }
                    }
                });
                match handed {
                    Some(bytes) => Had::Bytes(bytes),
                    None => Had::Kept("its source cannot give it now"),
                }
            }
        };
        self.pictures.ask_artwork(item, origin);
    }

    /// Whether the image of the tile, drawn now, has a picture that is shown as given: the tile's icon is one, and the
    /// node has the picture. A tile whose picture is not had yet is drawn without it.
    fn shows_as_given(&mut self, tile: &Tile) -> bool {
        match &tile.icon {
            Some(Icon::Picture {
                image,
                as_given: true,
                ..
            }) => self.pictures.get(image).is_some(),
            _ => false,
        }
    }

    /// The image of a tile at a size and the hash of its pixels, drawn once and then kept.
    ///
    /// A tile that cannot be rendered is drawn as an empty key with the frame of its live state, so that the
    /// key keeps its place on the surface and still shows what plays there; the log says why, once, because
    /// what cannot be rendered is kept like what can. The API still gives the key its label and its words.
    fn draw(&mut self, tile: &Tile, profile: Profile) -> (Image, String) {
        // An item's artwork is asked for after the drawing, as asking its source may take a moment.
        if let Some(ImageRef::Artwork(item)) = picture_of(tile)
            && !self.pictures.knows(&ImageRef::Artwork(*item))
        {
            self.wanted_artwork.insert(*item);
        }
        // A picture that has not been read is asked for, and the tile is drawn with what stands in for it; an item's
        // artwork that is not had is drawn as no icon, as the tile was before its source gave one.
        let picture = picture_of(tile).and_then(|image| self.pictures.get(image));
        let bare;
        let tile = match (picture_of(tile), &picture) {
            (Some(ImageRef::Artwork(_)), None) => {
                bare = Tile {
                    icon: None,
                    ..tile.clone()
                };
                &bare
            }
            _ => tile,
        };
        let number = picture.as_ref().map(|(_, number)| *number);
        // The station says how much of a key's edge its surfaces hide, which the profile has; the tile is drawn inside
        // it (ADR 0022). Its shift is not drawn here: it moves only what the devices are sent.
        let key = (tile.clone(), profile, number);
        if let Some(rendered) = self.rendered.get(&key) {
            return rendered.clone();
        }
        let picture = picture.as_ref().map(|(picture, _)| &**picture);
        let image = match (self.renderer)(tile, picture, &profile, &self.theme, &self.fonts) {
            Ok(drawn) => image_of(&drawn),
            Err(error) => {
                self.log.push(format!(
                    "the tile {tile:?} cannot be rendered and is shown as an empty key: {error}"
                ));
                let empty = Tile {
                    live: tile.live,
                    ..Tile::default()
                };
                match (self.renderer)(&empty, None, &profile, &self.theme, &self.fonts) {
                    Ok(drawn) => image_of(&drawn),
                    // An empty tile has no text to shape; should it fail all the same, the key is the
                    // background colour, which needs no renderer.
                    Err(_) => {
                        let background = self.theme.background;
                        let pixels = usize::from(profile.size) * usize::from(profile.size);
                        Image {
                            width: profile.size,
                            height: profile.size,
                            rgb: [background.0, background.1, background.2].repeat(pixels),
                        }
                    }
                }
            }
        };
        let hash = api::hash(&image);
        self.images.insert(hash.clone(), image.clone());
        let rendered = (image, hash);
        self.rendered.insert(key, rendered.clone());
        rendered
    }

    /// Draws every surface again with the tiles it was last sent: the render profile changed and the core's tiles
    /// did not. Only keys whose image changes are sent.
    fn draw_again(&mut self) {
        let surfaces: Vec<SurfaceId> = self.sent.keys().copied().collect();
        for surface in surfaces {
            let (Some(tiles), Some(shown)) = (self.sent.get(&surface), self.screens.get(&surface))
            else {
                continue;
            };
            let (tiles, screen) = (tiles.clone(), shown.screen.clone());
            let (page, pages) = (shown.page as usize, shown.pages as usize);
            self.show(surface, &screen, page, pages, tiles);
        }
        self.keep_shown_images();
    }

    /// Gives the screens that surfaces show the names the configuration gives them now, and the household's times of
    /// the gestures. The core sends a surface tiles when they, their screen or their page change; a screen that is
    /// only renamed changes none of them, so the surface keeps its images and the clients of the API are told the new
    /// name and times here.
    fn rename_screens(&mut self) {
        let times = self.config.gestures;
        for (surface, shown) in &mut self.screens {
            let name = self.core.screen_name(*surface, &shown.screen);
            let name = name.unwrap_or_default();
            let timed = (shown.long_press_ms, shown.double_press_ms)
                == (times.long_press_ms, times.double_press_ms);
            if shown.name == name && timed {
                continue;
            }
            shown.name = name.to_owned();
            shown.long_press_ms = times.long_press_ms;
            shown.double_press_ms = times.double_press_ms;
            let device = self.surfaces.values().find_map(|instance| {
                let mut devices = instance.devices.iter();
                devices
                    .find(|(_, (id, _))| id == surface)
                    .map(|(device, _)| device)
            });
            if let Some(named) = device.and_then(|device| device.parse().ok()) {
                self.changes.push(stream::Event::SurfaceChanged {
                    surface: named,
                    screen: shown.clone(),
                });
            }
        }
    }

    /// Hands a play request to the output, or an announcement's clip to play over what it plays (`overlay`). If the
    /// output refuses it, the core is told that it stopped, so that the tile does not stay "starting" for ever and
    /// the announcement is over.
    fn play(
        &mut self,
        output: &ConfigKey,
        play: PlayId,
        plan: &Plan,
        title: String,
        // Where to start, and the account of the request (contract 0.14).
        (start_ms, account): (u64, Option<String>),
        overlay: Option<jukelet_core::announce::Strategy>,
    ) {
        let found = self.outputs.values_mut().find_map(|instance| {
            let device = instance.devices.iter().find(|(_, key)| *key == output);
            device.map(|(device, _)| (device.clone(), &mut instance.plugin))
        });
        // Where a transformer serves it, by this machine's address as it is now: a node that started before the
        // network gave it one, or whose address changed since, still hands out one that a speaker reaches.
        let base = match (plan.via, &self.media_base) {
            (Some(_), Some(base)) => Some(named_now(base, &*self.find_address)),
            _ => None,
        };
        // What the output is handed: the form itself, or the address a transformer serves it at.
        let form = match (plan.via, &plan.form, base) {
            (None, form, _) => Ok(plugin_form(form)),
            (Some(_), _, Some(Err(reason))) => Err(reason),
            (Some(Transformer::FileServer), Form::LocalFile { path, encoding }, Some(Ok(base))) => {
                let name = api::media_name(&self.media_secret, path);
                let url = format!("{base}/{name}");
                self.media
                    .insert(name, api::Media::File(PathBuf::from(path)));
                Ok(PlayableForm::HttpStream(HttpStream {
                    url,
                    encoding: plugin_encoding(encoding),
                    live: false,
                }))
            }
            (
                Some(Transformer::StreamProxy),
                Form::HttpStream {
                    url: source,
                    encoding,
                    live,
                    ..
                },
                Some(Ok(base)),
            ) => {
                let name = api::stream_name(&self.media_secret, source);
                let url = format!("{base}/{name}");
                self.media.insert(name, api::Media::Stream(source.clone()));
                Ok(PlayableForm::HttpStream(HttpStream {
                    url,
                    encoding: plugin_encoding(encoding),
                    live: *live,
                }))
            }
            (Some(transformer), _, _) => {
                Err(format!("this node has no {transformer:?} for this item"))
            }
        };
        let stream = match &form {
            Ok(PlayableForm::HttpStream(stream)) => Some(stream.url.clone()),
            _ => None,
        };
        let handed = form.as_ref().ok().map(trace::form);
        let result = match (found, form) {
            (None, _) => Err((format!("the output '{output}' is gone"), true)),
            (Some(_), Err(reason)) => Err((reason, true)),
            (Some((device, plugin)), Ok(form)) => match overlay {
                None => plugin.play(
                    device,
                    PlayRequest {
                        play: play.0,
                        form,
                        title,
                        start_ms,
                        account,
                    },
                ),
                Some(strategy) => {
                    let clip = Clip {
                        play: play.0,
                        form,
                        title,
                    };
                    match strategy {
                        jukelet_core::announce::Strategy::NativeOverlay => {
                            plugin.announce(device, clip, Overlay::NativeOverlay)
                        }
                        jukelet_core::announce::Strategy::Duck => {
                            plugin.announce(device, clip, Overlay::Duck)
                        }
                        // The core hands the others over as play requests.
                        _ => Err(PluginError::NotSupported),
                    }
                }
            }
            .map_err(|error| match error {
                // An output answers `timeout` for a request it cannot take now, as one that paces its own requests
                // does (contract 0.14, `output.play`): the device and the network are as they were. How long until
                // it can is the output's to say; the host does not know it.
                PluginError::Timeout => (
                    format!(
                        "the output '{output}' could not take the request now (Timeout), which is no sign of the \
                         network: nothing plays"
                    ),
                    false,
                ),
                error => (
                    format!("the output '{output}' refused to play: {error:?}"),
                    true,
                ),
            }),
        };
        self.note_left_playing(output, true);
        let what = handed.as_deref().unwrap_or("what it cannot be handed");
        self.log.trace(match &result {
            Ok(()) => format!(
                "the output '{output}' took request {}: {what}, {}",
                play.0,
                trace::from(start_ms)
            ),
            Err(_) => format!(
                "the output '{output}' was handed request {}: {what}; it refused it",
                play.0
            ),
        });
        // An overlay plays beside the output's request, whose stream clients go on fetching. A request the output took
        // takes it from what someone else played there.
        if result.is_ok() && overlay.is_none() {
            self.handed(output, stream);
            self.elsewhere.remove(output);
        }
        if let Err((reason, far)) = result {
            // A start that failed may be the first to see the network go (ADR 0018); an overlay refused is the
            // device's answer, not the network's, and so is a request the output cannot take now.
            if overlay.is_none()
                && far
                && let Some(probe) = &self.probe
            {
                probe.ask();
            }
            // The core takes the request for a start that failed, and the log line of that names the reason.
            self.refusal = Some(reason);
            self.step(Input::TransportChanged {
                output: output.clone(),
                play,
                state: Transport::Stopped,
            });
            if let Some(reason) = self.refusal.take() {
                self.log.push(reason);
            }
            // The core took what someone else played there for over when it asked for the request (contract 0.12),
            // but a request refused at once never reached the device, where it plays on: the core is told again.
            if overlay.is_none()
                && let Some(foreign) = self.elsewhere.get(output).cloned()
            {
                self.step(Input::ForeignChanged {
                    output: output.clone(),
                    playing: Some(foreign),
                });
            }
        }
    }

    /// Tells the output to take a volume. It reports the volume it took; a refusal is logged and the core told.
    fn set_volume(&mut self, output: &ConfigKey, percent: u8) {
        let found = self.outputs.values_mut().find_map(|instance| {
            let device = instance.devices.iter().find(|(_, key)| *key == output);
            device.map(|(device, _)| (device.clone(), &mut instance.plugin))
        });
        let refused = match found {
            None => Some(format!(
                "the output '{output}' is gone; the volume {percent} was not set"
            )),
            Some((device, plugin)) => (plugin.set_volume(device, percent).err()).map(|error| {
                format!("the output '{output}' did not take the volume {percent}: {error:?}")
            }),
        };
        // The core is told at once, so that it does not wait for an answer that will not come.
        if let Some(reason) = refused {
            self.note_left_playing(output, false);
            self.log.push(reason);
            self.step(Input::VolumeNotSet {
                output: output.clone(),
            });
        }
    }

    /// Tells the output to stop. The output reports that it stopped; nothing is assumed here.
    fn stop_output(&mut self, output: &ConfigKey) {
        let found = self.outputs.values_mut().find_map(|instance| {
            let device = instance.devices.iter().find(|(_, key)| *key == output);
            device.map(|(device, _)| (device.clone(), &mut instance.plugin))
        });
        if let Some((device, plugin)) = found
            && let Err(error) = plugin.stop(device)
        {
            self.note_left_playing(output, false);
            self.log
                .push(format!("the output '{output}' refused to stop: {error:?}"));
        }
    }

    /// Tells the output to pause, or to go on. One that refuses keeps playing or stays paused, as it reports, and the
    /// log says why.
    fn pause_output(&mut self, output: &ConfigKey, pause: bool) {
        let found = self.outputs.values_mut().find_map(|instance| {
            let device = instance.devices.iter().find(|(_, key)| *key == output);
            device.map(|(device, _)| (device.clone(), &mut instance.plugin))
        });
        let verb = if pause { "pause" } else { "go on" };
        let done = match found {
            None => Err(format!("the output '{output}' is gone and did not {verb}")),
            Some((device, plugin)) => match pause {
                true => plugin.pause(device),
                false => plugin.resume(device),
            }
            .map_err(|error| format!("the output '{output}' did not {verb}: {error:?}")),
        };
        // The core must know, or the key would say nothing of a press that did nothing.
        if let Err(reason) = done {
            self.note_left_playing(output, false);
            self.log.push(reason);
            self.step(Input::PlayPauseNotDone {
                output: output.clone(),
            });
        }
    }
}

/// The render profile of a key of `size` pixels on a surface of `station`: its hidden edge, and its shift. The
/// shift is not drawn: it moves only what a device is sent (see [`for_device`]), and the renderer knows it so that
/// a picture shown as given keeps clear of what the device cuts.
fn profile_of(station: &Station, size: u16) -> Profile {
    Profile::hiding(size, station.hidden_edge).moved_by(station.shift.right, station.shift.down)
}

/// How many HTTP requests of rules may be on their way at once; one more is not sent, and the log says so.
const SENDING_AT_ONCE: usize = 8;

/// A request of the configuration with its secrets filled in from the identity data, and the secrets it holds, so
/// that what is said of it can leave them out; or why it cannot be sent.
fn fill_in(
    written: &jukelet_core::request::Request,
    identity: Option<&Identity>,
) -> Result<(http::Outgoing, Vec<String>), String> {
    use jukelet_core::request::Value;
    let mut secrets = Vec::new();
    let mut value = |value: &Value| -> Result<String, String> {
        match value {
            Value::Text(text) => Ok(text.clone()),
            Value::Secret(name) => {
                let found = identity.and_then(|identity| identity.secret(name.as_str()));
                match (found, identity) {
                    (Some(secret), _) => {
                        secrets.push(secret.to_owned());
                        Ok(secret.to_owned())
                    }
                    (None, Some(_)) => Err(format!(
                        "the secret '{name}' is not set: set it with `jukeletd secret {name} --state <folder>` and \
                         start the node again, which reads secrets when it starts"
                    )),
                    (None, None) => Err(format!(
                        "the secret '{name}' cannot be read: the node runs without a state folder"
                    )),
                }
            }
        }
    };
    let url = value(&written.url)?;
    let mut headers = Vec::new();
    for (name, written) in &written.headers {
        headers.push((name.clone(), value(written)?));
    }
    let body = written.body.as_ref().map(&mut value).transpose()?;
    if matches!(written.url, Value::Secret(_)) {
        jukelet_core::request::check_url(&url)
            .map_err(|_| "the URL its secret holds is not one a request may have: http:// or https:// and a host".to_owned())?;
    }
    if (headers.iter()).any(|(_, value)| value.contains(['\r', '\n'])) {
        return Err("a header's value is one line".into());
    }
    let outgoing = http::Outgoing {
        method: written.method,
        url,
        headers,
        body,
    };
    Ok((outgoing, secrets))
}

/// `reason` with every secret in it left out: one pass over it, which at each place leaves out the longest secret that
/// starts there, so that neither a part of a secret nor the mark that stands for one is left out again.
fn redacted(reason: String, secrets: &[String]) -> String {
    let mut secrets: Vec<&str> = (secrets.iter())
        .map(String::as_str)
        .filter(|secret| !secret.is_empty())
        .collect();
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    let mut said = String::with_capacity(reason.len());
    let mut rest = reason.as_str();
    while let Some(next) = rest.chars().next() {
        match secrets.iter().find(|secret| rest.starts_with(**secret)) {
            Some(secret) => {
                said.push_str("[secret]");
                rest = &rest[secret.len()..];
            }
            None => {
                said.push(next);
                rest = &rest[next.len_utf8()..];
            }
        }
    }
    said
}

#[cfg(test)]
mod request_tests {
    use super::*;
    use jukelet_core::request::{Method, Request, Value};

    #[test]
    fn what_is_said_of_a_request_leaves_its_secrets_out() {
        let secrets = vec!["s3cr3t-made-up".to_owned()];
        assert_eq!(
            redacted(
                "http://hooks.example/s3cr3t-made-up refused".into(),
                &secrets
            ),
            "http://hooks.example/[secret] refused"
        );
        let secrets = vec!["Bearer x".to_owned(), "e".to_owned()];
        assert_eq!(
            redacted("sent Bearer x".into(), &secrets),
            "s[secret]nt [secret]"
        );
    }

    #[test]
    fn a_url_that_is_a_secret_is_checked_when_it_is_filled_in() {
        let folder = std::env::temp_dir().join(format!("jukelet-fill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut identity = Identity::open(&folder).unwrap();
        identity
            .set_secret("hook", "ftp://hooks.example/x")
            .unwrap();
        let request = Request {
            method: Method::Get,
            url: Value::Secret("hook".parse().unwrap()),
            headers: Vec::new(),
            body: None,
        };
        let refused = fill_in(&request, Some(&identity)).unwrap_err();
        assert!(!refused.contains("hooks.example"), "{refused}");
        identity
            .set_secret("hook", "https://hooks.example/x")
            .unwrap();
        let (outgoing, secrets) = fill_in(&request, Some(&identity)).unwrap();
        assert_eq!(outgoing.url, "https://hooks.example/x");
        assert_eq!(secrets, ["https://hooks.example/x"]);
        assert!(fill_in(&request, None).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// A PIN to check against the identity data.
#[derive(Clone)]
struct PinJob {
    identity: Arc<Identity>,
    profile: ConfigKey,
    pin: String,
    check: u32,
}

impl PinJob {
    /// Checks the PIN, which takes as long as the hash is meant to.
    fn answer(&self) -> Input {
        let outcome = match self
            .identity
            .check_pin(&self.profile.to_string(), &self.pin)
        {
            true => PinOutcome::Right,
            false => PinOutcome::Wrong,
        };
        Input::PinChecked {
            profile: self.profile.clone(),
            outcome,
            check: self.check,
        }
    }
}

/// What the core is set up with for each station of the configuration, in its order. A station whose output cannot be
/// named, which starting and applying refuse ([`unnamed_outputs`]), is left out.
fn station_setups(config: &Config) -> Vec<StationSetup> {
    (config.stations.iter())
        .filter_map(|station| {
            Some(StationSetup {
                key: station.key.clone(),
                profiles: station.profiles.clone(),
                output: output_key(&station.output, &station.device)?,
                light: station.light,
            })
        })
        .collect()
}

/// The rules of `config` set off by the clock that would play an item whose source, as far as `core` knows it now, does
/// not let it play by itself at a set time (`no-alarm`, ADR 0015), each with the item as the log names it: its title,
/// and its source and path as the configuration writes them.
fn alarms(
    core: &Core,
    config: &Config,
    placed: &BTreeMap<ItemId, usize>,
) -> Vec<(ConfigKey, String)> {
    (core.alarms(&config.rules).into_iter())
        .map(|(rule, item)| {
            let title = core.title(item).unwrap_or("an item");
            let named = placed.get(&item).and_then(|at| config.items.get(*at));
            let at = named.map_or_else(
                || format!("{item}"),
                |known| format!("{}/{}", known.source, known.external),
            );
            (rule, format!("'{title}' ({at})"))
        })
        .collect()
}

/// The line of the node's log for a rule of the clock that the node runs and that would play a `no-alarm` item.
fn alarm_said(rule: &ConfigKey, what: &str) -> String {
    format!(
        "the rule '{rule}' would play {what} at a set time, which its source does not allow (no-alarm): it is \
         refused each time it fires"
    )
}

/// The problems of the stations whose output cannot be named.
fn unnamed_outputs(config: &Config) -> Vec<String> {
    (config.stations.iter())
        .filter(|station| output_key(&station.output, &station.device).is_none())
        .map(|station| {
            format!(
                "station '{}': the device '{}' of output '{}' cannot be named; a device identifier is a lower-case \
                 key for now",
                station.key, station.device, station.output
            )
        })
        .collect()
}

/// The output that the station `key` plays on, if the configuration has the station.
pub(crate) fn station_output(config: &Config, key: &ConfigKey) -> Option<ConfigKey> {
    let station = config.stations.iter().find(|station| station.key == *key)?;
    output_key(&station.output, &station.device)
}

/// How long the writes that may wait are kept in memory before they are kept in one batch: a press's interaction
/// records, so that a child who presses a key a second does not cost a write to the medium for each (ADR 0006).
const SOON: Duration = Duration::from_secs(2);

/// The journal of the interactions the station blocked (S-09), each entry a [`Journaled`] written as JSON.
pub(crate) const BLOCKED: &str = "blocked";
/// The collection of what the host keeps about the node itself: its identifier in [`IDENTIFIER`].
pub const NODE: &str = "node";
/// The node's identifier (F-NODE-3), as JSON text such as `"nod_028t5cy4tqkff"`.
pub const IDENTIFIER: &str = "identifier";
/// The collection of the waits the services of sources asked for (D232): a record for each source whose service asked
/// to be left alone, its key the source's key and its value the source's plugin and the moment the wait ends, in
/// seconds since 1970 in UTC, as `spotify 1796753454`. A node that restarts within a wait does not ask the source
/// until it ends.
pub const SERVICE_WAITS: &str = "service-waits";
/// How many entries of [`BLOCKED`], of the rule log and of the audit trail are kept in all, unless more are of the
/// last [`KEPT_DAYS`] days.
const KEPT_ENTRIES: u64 = 1000;
/// How many days of entries of [`BLOCKED`], of the rule log and of the audit trail are kept, however many they are.
const KEPT_DAYS: u64 = 90;
/// 2020-01-01 in milliseconds since 1970: a clock before it has not been set.
const CLOCK_SET: u64 = 1_577_836_800_000;

/// An entry of [`BLOCKED`]: when, in milliseconds since 1970 in UTC as the time service had it, with its confidence
/// (none for the system's time before the node read a clock, and in entries written before 0.3), on which station,
/// and what.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Journaled {
    pub(crate) at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) confidence: Option<jukelet_core::time::Confidence>,
    pub(crate) station: ConfigKey,
    pub(crate) what: Blocking,
}

/// When an entry of a journal kept as D83 says was written, as each such journal writes it; an entry without it is
/// taken as old.
#[derive(serde::Deserialize)]
struct Stamped {
    #[serde(default)]
    at: Option<u64>,
}

/// How many records a scan of the store asks for at once while a collection is read whole.
const SCAN: usize = 256;

/// A node identifier from eight bytes that `fill` gives, and what to log about it. Where `fill` gives none, the time
/// `now` in nanoseconds serves, and the log says so. Zero is no node's, as the core's identifiers carry it before the
/// node is named: a draw of zero, which random bytes give once in 2^64, becomes one.
fn drawn_identifier(
    fill: impl FnOnce(&mut [u8]) -> Result<(), getrandom::Error>,
    now: SystemTime,
) -> (NodeId, Option<String>) {
    let mut bytes = [0; 8];
    let said = fill(&mut bytes).err().map(|error| {
        let since = (now.duration_since(SystemTime::UNIX_EPOCH)).unwrap_or_default();
        bytes = (since.as_nanos() as u64).to_le_bytes();
        format!(
            "the system gave no random bytes for the node's identifier: {error}; the clock's time serves"
        )
    });
    (NodeId::new(u64::from_le_bytes(bytes).max(1)), said)
}

/// Every record of a collection, in key order, scanned in pieces of [`SCAN`].
fn read_whole(store: &dyn Store, collection: &str) -> Result<Vec<Record>, StoreError> {
    let mut records: Vec<Record> = Vec::new();
    loop {
        // Just after the last key read: the smallest key greater than it.
        let from = records
            .last()
            .map_or_else(String::new, |last| format!("{}\0", last.key));
        let piece = store.scan(collection, &from, SCAN)?;
        let done = piece.len() < SCAN;
        records.extend(piece);
        if done {
            return Ok(records);
        }
    }
}

/// The announcement of a sound in `form`, as `said` asked for it, which waited `waited` ms for its sound.
fn announced(said: Said, form: Form, title: String, waited: u64) -> Input {
    Input::Announce {
        request: jukelet_core::announce::Request {
            output: said.output,
            clip: jukelet_core::announce::Clip {
                forms: vec![form],
                title,
            },
            kind: said.kind,
            priority: said.priority,
            within_ms: said.within_ms.saturating_sub(waited),
            surface: said.surface,
        },
    }
}

/// Why what `said` asked for is not announced.
fn not_said(said: Said, reason: Unspoken) -> Input {
    Input::NotSaid {
        output: said.output,
        surface: said.surface,
        reason,
    }
}

/// The picture a tile shows as its icon, if it shows one.
fn picture_of(tile: &Tile) -> Option<&ImageRef> {
    match &tile.icon {
        Some(Icon::Picture { image, .. }) => Some(image),
        _ => None,
    }
}

/// What a device is sent of a rendered tile: the tile moved by the station's shift, for a device whose image sits
/// off-centre against its key windows (D14 of the plan for 0.1). What moves out of the key is cut, and the strip that
/// opens is `background`, the colour the renderer fills a tile and its hidden edge with, so that the strip looks
/// like the edge of the tile. The image the API serves and its hash stay those of the centred tile, as the owner
/// decided on 2026-12-01: the browser's copy of a surface is not moved.
fn for_device(image: Image, shift: Shift, background: jukelet_render::Rgb) -> Image {
    let pixels = usize::from(image.width) * usize::from(image.height);
    // An image whose bytes do not match its size, which the node never draws, goes as it is, for the plugin to judge.
    if shift == Shift::default() || image.rgb.len() != pixels * 3 {
        return image;
    }
    let Image { width, height, rgb } = image;
    let Some(drawn) = jukelet_render::Image::from_rgb(width, height, rgb) else {
        // Not reached: the number of bytes was checked above.
        return Image {
            width,
            height,
            rgb: Vec::new(),
        };
    };
    image_of(&drawn.shifted(shift.right, shift.down, background))
}

/// A rendered tile as the plugin contract carries an image.
fn image_of(drawn: &jukelet_render::Image) -> Image {
    Image {
        width: drawn.width(),
        height: drawn.height(),
        rgb: drawn.as_rgb().to_vec(),
    }
}

/// The place of the station's surface instance with this index; see [`SurfaceInstance::place`].
fn place(surfaces: &[PluginInstance], index: usize) -> String {
    let plugin = &surfaces[index].plugin;
    let before = surfaces[..index]
        .iter()
        .filter(|other| other.plugin == *plugin);
    format!("{plugin}/{}", before.count())
}

/// Creates an instance of an output plugin, under the next number, or says why the program has none.
fn new_output(
    plugins: &dyn Plugins,
    queue: &Queue,
    next: &mut usize,
    key: &ConfigKey,
    instance: &PluginInstance,
) -> Result<(usize, OutputInstance), String> {
    let number = *next;
    *next += 1;
    let sink = Box::new(Sink {
        queue: queue.clone(),
        origin: Origin::Output(number),
    });
    let made = |fuse: &Fuse| plugins.fused_output(&instance.plugin, &instance.settings, sink, fuse);
    let what = format!("output '{key}' (plugin '{}')", instance.plugin);
    contain::made(Fuse::default(), what, made).map(|plugin| {
        let output = OutputInstance {
            key: key.clone(),
            instance: instance.clone(),
            plugin,
            devices: BTreeMap::new(),
            declared: BTreeMap::new(),
            names: BTreeMap::new(),
        };
        (number, output)
    })
}

/// Creates an instance of a surface plugin, under the next number, or says why the program has none.
fn new_surface(
    plugins: &dyn Plugins,
    queue: &Queue,
    next: &mut usize,
    station: &ConfigKey,
    instance: &PluginInstance,
    place: String,
) -> Result<(usize, SurfaceInstance), String> {
    let number = *next;
    *next += 1;
    let sink = Box::new(Sink {
        queue: queue.clone(),
        origin: Origin::Surface(number),
    });
    let made =
        |fuse: &Fuse| plugins.fused_surface(&instance.plugin, &instance.settings, sink, fuse);
    let what = format!(
        "surface '{place}' of station '{station}' (plugin '{}')",
        instance.plugin
    );
    contain::made(Fuse::default(), what, made).map(|plugin| {
        let surface = SurfaceInstance {
            station: station.clone(),
            instance: instance.clone(),
            place,
            plugin,
            devices: BTreeMap::new(),
            names: BTreeMap::new(),
        };
        (number, surface)
    })
}

fn titles_of(items: &[Item]) -> BTreeMap<ItemId, String> {
    (items.iter())
        .map(|item| (item.id, item.title.clone()))
        .collect()
}

/// How long the node waits before it asks sources again for items they could not reach: a moment the first time,
/// as a source that asks on a thread of its own has its answer by then, and then every 30 s.
pub const DESCRIBE_SOON: Duration = Duration::from_secs(2);

/// How often the node asks its sources which of their accounts are signed in (F-SRC-9): a sign-in that ran out, and
/// one made again, show on the tiles within this time. A source answers from what it knows, without asking its
/// service, so the asking costs no request there.
pub const ACCOUNTS_EVERY: Duration = Duration::from_secs(15);

/// How often the node reads its clock for the core's time service: a jump of the system's clock, a clock that becomes
/// synchronised and midnight are seen within this time.
pub const READ_CLOCK_EVERY: Duration = Duration::from_secs(5);
pub const DESCRIBE_AGAIN: Duration = Duration::from_secs(30);

/// How often the node asks its sources again for an item in sight whose source says no lifetime, as a folder of files
/// the node reads at no cost, so that a tile follows a file that was retagged, removed or added (D20); and for one in
/// sight that its source said it does not have. A source cannot say yet that its items changed; the draft's
/// `source.changes-since` waits for 1.0, and would change only when the node asks.
pub const DESCRIBE_EVERY: Duration = Duration::from_secs(60);

/// When a source last said an item, by the time the node has run, in milliseconds, before the node started for what
/// the cache kept, and for how many seconds the source lets it be kept, if it said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SaidAt {
    pub(crate) at_ms: i64,
    pub(crate) lifetime: Option<u32>,
}

impl SaidAt {
    /// Said now, when the node has run for `running`.
    fn now(running: Duration, lifetime: Option<u32>) -> Self {
        Self {
            at_ms: millis(running),
            lifetime,
        }
    }

    /// Kept by the cache at `kept`, by the machine's clock, which says `now` when the node has run for `running`.
    fn kept(running: Duration, now: SystemTime, kept: SystemTime, lifetime: Option<u32>) -> Self {
        let age = now.duration_since(kept).unwrap_or(Duration::MAX);
        Self {
            at_ms: millis(running).saturating_sub(millis(age)),
            lifetime,
        }
    }

    /// Whether what was said is over when the node has run for `running`: its lifetime has gone by, or
    /// [`DESCRIBE_EVERY`] where the source gave none, or said that it may not be kept at all, which is of what outlives
    /// the node, not of what it holds while it runs (D90).
    fn over(&self, running: Duration) -> bool {
        millis(running).saturating_sub(self.at_ms) >= millis(self.life())
    }

    /// When, by the time the node has run, what was said is over ([`Self::over`]).
    fn ends(&self) -> Duration {
        let ends = self.at_ms.saturating_add(millis(self.life()));
        Duration::from_millis(u64::try_from(ends).unwrap_or(0))
    }

    /// How long what was said holds: its lifetime, or [`DESCRIBE_EVERY`] where the source gave none.
    fn life(&self) -> Duration {
        match self.lifetime {
            Some(seconds) if seconds > 0 => Duration::from_secs(u64::from(seconds)),
            _ => DESCRIBE_EVERY,
        }
    }
}

/// A duration in milliseconds, as far as an `i64` holds it.
fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// Where each item of the configuration is among its items, by its identifier; an item placed twice is found at its
/// first place.
fn placed_in(config: &Config) -> BTreeMap<ItemId, usize> {
    let mut placed = BTreeMap::new();
    for (at, item) in config.items.iter().enumerate() {
        placed.entry(item.id).or_insert(at);
    }
    placed
}

/// The words of the log for a source out of reach, which are not said again at each retry.
const OUT_OF_REACH: &str = "could not be reached for";

/// Which accounts of each source are signed in, as its plugin says.
type SignedIn = BTreeMap<ConfigKey, BTreeMap<Slug, bool>>;

/// What the node knows of the sign-ins of its sources when it asks them for items.
struct SignIns<'a> {
    /// The sources that ask for a sign-in as a whole.
    refusing: &'a BTreeSet<ConfigKey>,
    signed_in: &'a SignedIn,
}

/// The account that a source is asked with for what an item of the configuration is (contract 0.11), and whether it
/// stands in for the item's own; no account for a source that the configuration gives none.
///
/// An item of the configuration is described once, for every screen that shows it, and what an item is does not
/// depend on the account. Its own account is the one that `core.account.<source>` names for it and for nobody in
/// particular: the source's default account, or what the configuration sets for the household or for the item (a
/// value for the item's type does not count, as the type is what is being asked). While that account is not signed
/// in and another of the source is, the other is asked instead, so that the profiles that listen with an account
/// that is signed in have their tiles (F-SRC-9); a tile of a profile whose account is not signed in says so all the
/// same, as the core decides that by the profile's account.
fn account_to_describe(
    config: &Config,
    signed_in: &SignedIn,
    source: &ConfigKey,
    item: ItemId,
) -> (Option<String>, bool) {
    if (config.sources.get(source)).is_none_or(|written| written.accounts.is_empty()) {
        return (None, false);
    }
    let context = jukelet_core::behaviour::Context {
        item: Some(item),
        ..Default::default()
    };
    let key = jukelet_core::behaviour::account_key(source.name());
    let Some(jukelet_core::behaviour::Value::Text(own)) = config.behaviours.value(&key, &context)
    else {
        return (None, false);
    };
    let signed_in = signed_in.get(source);
    let is_signed_in = |account: &str| {
        signed_in.is_some_and(|accounts| {
            (accounts.iter()).any(|(known, signed_in)| *signed_in && known.as_str() == account)
        })
    };
    if is_signed_in(own) {
        return (Some(own.clone()), false);
    }
    let other = signed_in
        .and_then(|accounts| accounts.iter().find(|(_, signed_in)| **signed_in))
        .map(|(account, _)| account.to_string());
    match other {
        Some(other) => (Some(other), true),
        // None is signed in, or the node does not know: the source says what it needs.
        None => (Some(own.clone()), false),
    }
}

/// Asks the sources of `which`, items of the configuration found by `placed`, what they are now, in this order: the
/// items in sight, as only those are described (D230). What the sources describe is returned with how long they let
/// it be kept, and what the cache kept of an item whose source cannot say it now (NF-OFF-3); an item that a source
/// does not have is said so, and what is said is said of the item it is about. Whether some were left out because
/// their source could not be reached, or did not answer in time, is returned too, so that they are asked for again,
/// and which were left out because their source does not have them. What this costs grows with `which`, not with
/// the items the configuration places.
fn describe(
    sources: &mut BTreeMap<ConfigKey, SourceInstance>,
    config: &Config,
    placed: &BTreeMap<ItemId, usize>,
    which: &[ItemId],
    SignIns {
        refusing,
        signed_in,
    }: SignIns,
    log: &mut Vec<(ItemId, String)>,
    cache: Option<&Cache>,
) -> Described {
    let mut described = Vec::new();
    let mut unreached = BTreeSet::new();
    let mut away = BTreeSet::new();
    let mut missing = BTreeSet::new();
    let mut failed = BTreeSet::new();
    let mut kept = Vec::new();
    let mut unwritten = None;
    let mut urls = BTreeMap::new();
    // A source that asks for a sign-in as a whole (`refusing`) and still does is not asked for each of its items:
    // once it has refused one in this round, the others count as refused too. Any other source is asked for every
    // item, as a refusal is of the item it answers.
    let mut refused: BTreeSet<ConfigKey> = BTreeSet::new();
    let mut asked = BTreeSet::new();
    let mut unsigned_items = BTreeSet::new();
    let now = wall();
    for id in which {
        let Some(item) = placed.get(id).and_then(|at| config.items.get(*at)) else {
            continue;
        };
        let instance = sources
            .get_mut(&item.source)
            .expect("validation checked that the source exists");
        let kind = instance.instance.plugin.clone();
        let source = &mut instance.plugin;
        asked.insert(item.id);
        // A source whose plugin failed is asked nothing until it is made anew (F-PLG-4).
        if source.inner.failed() {
            failed.insert(item.id);
            continue;
        }
        let (account, stands_in) = account_to_describe(config, signed_in, &item.source, item.id);
        let answer = match refused.contains(&item.source) {
            true => Err(PluginError::AuthorisationNeeded),
            false => (source.get(item.external.clone(), account.clone())).and_then(|described| {
                let forms = source.forms(item.external.clone(), account.clone())?;
                Ok((described, forms))
            }),
        };
        // An account that stands in for the item's own cannot say that the item is not there: only its own can, once
        // it is signed in.
        let answer = match answer {
            Err(PluginError::NotFound) if stands_in => Err(PluginError::AuthorisationNeeded),
            other => other,
        };
        match answer {
            Ok((answered, forms)) => {
                let cache_for = answered.cache_for;
                let (item_now, url) = described_item(item, &kind, answered, &forms, log);
                urls.insert(item.id, url);
                if let Some(cache) = cache
                    && let Err(error) = cache.keep_for(&item_now, cache_for, now)
                    && cache.first_failure()
                {
                    unwritten = Some(error);
                }
                described.push((item_now, cache_for));
            }
            Err(error) => {
                // What the source said before, while it cannot say it now (NF-OFF-3): the tile looks as it did, and
                // the source is asked again all the same.
                let from_cache = matches!(
                    error,
                    PluginError::Timeout
                        | PluginError::Unreachable(_)
                        | PluginError::AuthorisationNeeded
                        | PluginError::RateLimited(_)
                )
                .then(|| cache.and_then(|cache| cache.item(item.id, now)))
                .flatten();
                let cached = from_cache.is_some();
                kept.extend(from_cache);
                // A source that asks on a thread of its own answers `timeout` until its answer comes: not a
                // failure to say, only a reason to ask again.
                // So does a source whose service asks to wait: the item is asked for again, which costs the service
                // nothing until the wait is over, and the log said when the wait began.
                if matches!(error, PluginError::Timeout | PluginError::RateLimited(_)) {
                    unreached.insert(item.id);
                    continue;
                }
                let far = matches!(error, PluginError::Unreachable(_));
                if far {
                    unreached.insert(item.id);
                    away.insert(item.id);
                }
                // A source that needs a sign-in to say the item is asked again, as one out of reach is, and at once
                // when an account of it is signed in again; the item is not offline, and its tile says what it
                // needs (F-SRC-9).
                let unsigned = error == PluginError::AuthorisationNeeded;
                if unsigned {
                    unreached.insert(item.id);
                    unsigned_items.insert(item.id);
                    if refusing.contains(&item.source) {
                        refused.insert(item.source.clone());
                    }
                }
                if error == PluginError::NotFound {
                    missing.insert(item.id);
                    if let Some(cache) = cache {
                        cache.forget(item.id);
                    }
                }
                let instead = match cached {
                    true => "; its tiles show what the cache kept of it",
                    false => "",
                };
                log.push((item.id, match (far, unsigned) {
                    (true, _) => format!(
                        "source '{}' {OUT_OF_REACH} '{}' ({error:?}); it is asked again in a moment, then every {} \
                         s while its tiles are in sight{instead}",
                        item.source,
                        item.external,
                        DESCRIBE_AGAIN.as_secs()
                    ),
                    (false, true) => format!(
                        "source '{}' {OUT_OF_REACH} '{}': it needs a sign-in; the source is asked again every {} \
                         s while its tiles are in sight{instead}",
                        item.source,
                        item.external,
                        DESCRIBE_AGAIN.as_secs()
                    ),
                    (false, false) => format!(
                        "source '{}' does not offer '{}' ({error:?}); its tiles will not play",
                        item.source, item.external
                    ),
                }));
            }
        }
    }
    Described {
        described,
        unreached,
        away,
        missing,
        failed,
        kept,
        unwritten,
        urls,
        asked,
        unsigned: unsigned_items,
    }
}

/// The item of the configuration `placed` as its source describes it now, with its forms, and where its artwork is
/// on the network if the source gives an address; a form the domain does not take is left out, and said.
fn described_item(
    placed: &ItemAtSource,
    kind: &Slug,
    described: jukelet_plugin_api::types::Item,
    forms: &[jukelet_plugin_api::types::PlayableForm],
    log: &mut Vec<(ItemId, String)>,
) -> (Item, Option<String>) {
    let forms = forms.iter().filter_map(|form| match domain_form(form) {
        Ok(form) => Some(form),
        Err(reason) => {
            log.push((
                placed.id,
                format!(
                    "source '{}', item '{}': {reason}",
                    placed.source, placed.external
                ),
            ));
            None
        }
    });
    let url = match &described.artwork {
        Some(PluginArtwork::Url(url)) => Some(url.clone()),
        _ => None,
    };
    let item = Item {
        id: placed.id,
        title: described.title,
        forms: forms.collect(),
        item_type: described.kind.map(item_type),
        has_children: described.has_children,
        artwork: described.artwork.is_some(),
        policy: policy(described.policy),
        ancestors: (described.ancestors.iter())
            .map(|ancestor| ItemId::derive(kind, ancestor))
            .collect(),
    };
    (item, url)
}

/// What the core and the log were last told of the connections; at first, that everything is there, as the core
/// takes it to be.
#[derive(PartialEq, Eq)]
struct Told {
    local: bool,
    internet: bool,
    /// Whether the log said that the internet is away, and not yet that it is back.
    said_away: bool,
    away: BTreeSet<ItemId>,
}

impl Default for Told {
    fn default() -> Self {
        Self {
            local: true,
            internet: true,
            said_away: false,
            away: BTreeSet::new(),
        }
    }
}

/// The line of the log that says which items the cache gave, if any.
fn from_the_cache(kept: &BTreeSet<ItemId>) -> Option<String> {
    (!kept.is_empty()).then(|| {
        format!(
            "items shown as the cache kept them until their sources say them: {}",
            kept.len()
        )
    })
}

/// What the sources said of the items they were asked for: the items described, with how long their sources let them
/// be kept; those whose sources could not reach them or had not answered yet; of those, the ones whose sources said
/// they could not reach them (the rest are still waited for); and those the sources do not have.
struct Described {
    described: Vec<(Item, Option<u32>)>,
    unreached: BTreeSet<ItemId>,
    away: BTreeSet<ItemId>,
    missing: BTreeSet<ItemId>,
    /// The items of sources whose plugins failed, which were not asked for.
    failed: BTreeSet<ItemId>,
    /// What the cache kept of items whose sources could not say them now.
    kept: Vec<Item>,
    /// Why the cache could not keep what a source said, the first time since it last could: said whatever became of
    /// the item, as it is of the cache, not of the item.
    unwritten: Option<String>,
    /// Of the items described, where their artwork is on the network, if their sources give an address.
    urls: BTreeMap<ItemId, Option<String>>,
    /// The items their sources were asked for, or counted as refused without asking.
    asked: BTreeSet<ItemId>,
    /// Of those, the ones answered `authorisation-needed`.
    unsigned: BTreeSet<ItemId>,
}

fn unavailable(kind: &str, key: &ConfigKey, plugin: &Slug, reason: &str) -> String {
    format!("{kind} '{key}': the plugin '{plugin}' is not available: {reason}")
}

/// The key the core knows an output device by: `<instance>/<device>`.
fn output_key(instance: &ConfigKey, device: &str) -> Option<ConfigKey> {
    format!("{instance}/{device}").parse().ok()
}

fn scheme_of(text: &str) -> Option<Scheme> {
    match text {
        "http" => Some(Scheme::Http),
        "https" => Some(Scheme::Https),
        _ => None,
    }
}

/// A form as a plugin reports it, in the core's vocabulary (ADR 0015).
fn domain_form(form: &PlayableForm) -> Result<Form, String> {
    match form {
        PlayableForm::ServiceUri(ServiceUri { service, uri }) => match service.parse() {
            Ok(service) => Ok(Form::ServiceUri {
                service,
                uri: uri.clone(),
            }),
            Err(_) => Err(format!("'{service}' is not the name of a service")),
        },
        PlayableForm::HttpStream(HttpStream {
            url,
            encoding,
            live,
        }) => {
            let scheme = url
                .split_once("://")
                .and_then(|(scheme, _)| scheme_of(scheme));
            match scheme {
                Some(scheme) => Ok(Form::HttpStream {
                    scheme,
                    url: url.clone(),
                    encoding: domain_encoding(encoding)?,
                    live: *live,
                }),
                None => Err(format!("'{url}' is not an http or https address")),
            }
        }
        PlayableForm::LocalFile(LocalFile { path, encoding }) => Ok(Form::LocalFile {
            path: path.clone(),
            encoding: domain_encoding(encoding)?,
        }),
    }
}

/// An encoding as a plugin reports it. A container or a codec is a word of `docs/plugin-api.md`, section 14, or
/// another lower-case word; one that is no such word makes the form unusable rather than unknown, so that a form an
/// output would not play is not taken for one it might.
fn domain_encoding(encoding: &PluginEncoding) -> Result<Encoding, String> {
    let word = |word: &Option<String>, what: &str| match word {
        None => Ok(None),
        Some(text) => {
            (text.parse().map(Some)).map_err(|_| format!("'{text}' is not the name of a {what}"))
        }
    };
    Ok(Encoding {
        container: word(&encoding.container, "container")?,
        codec: word(&encoding.codec, "codec")?,
    })
}

/// This machine's address on its local network, by which a speaker fetches the files of a server of every interface.
fn this_machine_on_the_network() -> Option<std::net::IpAddr> {
    #[cfg(feature = "native")]
    let found = crate::server::address_on_the_network();
    // Without the server there is no listener of every interface to name.
    #[cfg(not(feature = "native"))]
    let found = None;
    found
}

/// Where a file is served: `base` as it is, or, where its host is `0.0.0.0`, a server of every interface, with this
/// machine's address on its local network as `find` gives it now in that place.
fn named_now(base: &str, find: &dyn Fn() -> Option<std::net::IpAddr>) -> Result<String, String> {
    let Some(rest) = base.strip_prefix("http://0.0.0.0:") else {
        return Ok(base.to_owned());
    };
    let (port, path) = rest.split_once('/').unwrap_or((rest, ""));
    let port: u16 = port
        .parse()
        .map_err(|_| format!("the address of the node's files, {base}, has no port"))?;
    let address = find().ok_or_else(|| {
        "this machine has no address on the local network now, by which a speaker could fetch the file".to_owned()
    })?;
    let at = std::net::SocketAddr::new(address, port);
    Ok(match path {
        "" => format!("http://{at}"),
        path => format!("http://{at}/{path}"),
    })
}

fn plugin_encoding(encoding: &Encoding) -> PluginEncoding {
    PluginEncoding {
        container: encoding.container.as_ref().map(ToString::to_string),
        codec: encoding.codec.as_ref().map(ToString::to_string),
    }
}

/// The words of a list an output declares, in the core's vocabulary, and those that are no such word, which the
/// node passes over and names in its log.
fn words(list: &[String]) -> (Vec<jukelet_domain::id::Slug>, Vec<&str>) {
    let mut known = Vec::new();
    let mut unknown = Vec::new();
    for word in list {
        match word.parse() {
            Ok(word) => known.push(word),
            Err(_) => unknown.push(word.as_str()),
        }
    }
    (known, unknown)
}

fn plugin_form(form: &Form) -> PlayableForm {
    match form {
        Form::ServiceUri { service, uri } => PlayableForm::ServiceUri(ServiceUri {
            service: service.to_string(),
            uri: uri.clone(),
        }),
        Form::HttpStream {
            url,
            encoding,
            live,
            ..
        } => PlayableForm::HttpStream(HttpStream {
            url: url.clone(),
            encoding: plugin_encoding(encoding),
            live: *live,
        }),
        Form::LocalFile { path, encoding } => PlayableForm::LocalFile(LocalFile {
            path: path.clone(),
            encoding: plugin_encoding(encoding),
        }),
    }
}

/// The type of an item as the domain model names it, from the kind its source says.
fn item_type(kind: ItemKind) -> ItemType {
    match kind {
        ItemKind::Artist => ItemType::Artist,
        ItemKind::Album => ItemType::Album,
        ItemKind::Track => ItemType::Track,
        ItemKind::Playlist => ItemType::Playlist,
        ItemKind::Podcast => ItemType::Podcast,
        ItemKind::Episode => ItemType::Episode,
        ItemKind::Station => ItemType::Station,
        ItemKind::File => ItemType::File,
        ItemKind::Folder => ItemType::Folder,
    }
}

/// How many pictures of items the node asks for at each pump or tick.
pub const ARTWORK_AT_ONCE: usize = 4;

/// How many entries of a container a list shows at most. A folder or an album has far fewer; a directory of radio
/// stations may have tens of thousands, which no surface pages through.
pub const ENTRIES: usize = 500;

/// How many marks of favourites the node keeps to send at most, and for how long: a source that holds marks back
/// to five of an account in 30 s, as the Spotify plugin does, sends 50 in 5 minutes, and a mark that waited longer
/// than that is no longer what a listener just pressed for. One more than these is given up, the oldest first, and
/// the log says so.
pub const MARKS_KEPT: usize = 50;
pub const MARK_KEPT_FOR: Duration = Duration::from_secs(5 * 60);

/// How many albums of an artist play after an item of the artist (`core.next: artist`), from one page the source is
/// asked for: each costs a service a request or more.
pub const ARTIST_ALBUMS: usize = 10;

/// How many tracks of an artist entered to play are listed before the first plays: its albums are listed in order
/// until they hold this many, so that a first release of one track does not leave the queue at that track while
/// the others are waited for.
pub const ARTIST_FIRST_TRACKS: usize = 10;

/// How long the node asks a source that answers `timeout` again for the albums of an artist: longer than for a list,
/// as a service that counts its requests over a window of time may hold back the ten albums for most of one.
pub const ARTIST_WAIT: Duration = Duration::from_secs(30);

/// How long the node asks a source that answers `timeout` again for the entries of a container a press entered,
/// before it gives up and marks the key.
pub const LISTING_WAIT: Duration = Duration::from_secs(10);

/// What is said of the languages of the profiles of a configuration that the alphabets do not know: each searches by
/// letters with the Latin letters of [`letters::DEFAULT_LANGUAGE`] (D120). A profile on several stations is said once.
fn unknown_languages(config: &Config) -> Vec<String> {
    let mut said = BTreeSet::new();
    for station in &config.stations {
        for profile in station.profiles.selectable() {
            if let Some(language) =
                (profile.language.as_deref()).filter(|language| !letters::known(language))
            {
                said.insert(format!(
                    "profile '{}': there is no alphabet of the language '{language}'; it searches by letters with \
                     those of '{}'",
                    profile.key,
                    letters::DEFAULT_LANGUAGE
                ));
            }
        }
    }
    said.into_iter().collect()
}

/// A search of a node of a tree by letters, the nodes of trees it searches `from`, and how far each has been listed or
/// searched (F-EXP-4).
struct PendingSearch {
    node: NodeAt,
    from: Vec<NodeAt>,
    /// The account each source of `from` is asked for, of those that have accounts: the one of who pressed.
    accounts: BTreeMap<ConfigKey, String>,
    prefixes: Vec<String>,
    /// How far each node `from` has been listed: for a search without prefixes, and for a tree that does not search.
    listings: Vec<Progress>,
    /// What the tree of each node `from` found for each prefix; none where it is listed instead.
    found: Vec<Option<Vec<Prefixed>>>,
}

impl PendingSearch {
    fn new(
        node: NodeAt,
        from: Vec<NodeAt>,
        accounts: BTreeMap<ConfigKey, String>,
        prefixes: Vec<String>,
    ) -> Self {
        let found = (from.iter())
            .map(|_| {
                (!prefixes.is_empty())
                    .then(|| (prefixes.iter()).map(|_| Prefixed::default()).collect())
            })
            .collect();
        Self {
            listings: from.iter().map(|_| Progress::default()).collect(),
            found,
            node,
            from,
            accounts,
            prefixes,
        }
    }
}

/// What a tree found below a node for one prefix so far, and where it goes on.
#[derive(Debug, Default)]
struct Prefixed {
    entries: Vec<Listed>,
    cursor: Option<String>,
    done: bool,
    /// Whether the tree may have more than it found: it stopped at [`ENTRIES`], or the tree does not search.
    cut: bool,
}

/// A node that a press opened, the nodes of trees it lists `from`, and how far each has been listed.
struct PendingNode {
    node: NodeAt,
    from: Vec<NodeAt>,
    /// The account each source of `from` is asked for, of those that have accounts: the one of who pressed, so that
    /// a listing that takes several steps is of one account.
    accounts: BTreeMap<ConfigKey, String>,
    progress: Vec<Progress>,
    /// What the cache kept of each node `from` that its tree has not listed whole (D117), and whether the cache was
    /// read for it, so that it is read once.
    kept: Vec<Option<Below>>,
    consulted: Vec<bool>,
    /// Whether the node was shown as the cache kept it before every source answered: it is shown again when they do.
    shown: bool,
}

impl PendingNode {
    fn new(node: NodeAt, from: Vec<NodeAt>, accounts: BTreeMap<ConfigKey, String>) -> Self {
        Self {
            progress: from.iter().map(|_| Progress::default()).collect(),
            kept: from.iter().map(|_| None).collect(),
            consulted: from.iter().map(|_| false).collect(),
            node,
            from,
            accounts,
            shown: false,
        }
    }

    /// What is shown of each node `from`: what its tree listed, followed while it has more to list by what the cache
    /// kept beyond it, so that a screen shown as the cache kept it does not shrink to the first page; what the cache
    /// kept of one that has not answered; nothing of one that failed before it listed anything.
    fn shown_parts(&self) -> Vec<Option<Below>> {
        (self.progress.iter().zip(&self.kept))
            .map(|(progress, kept)| {
                // What an account listed is not shown once the account needs a sign-in.
                let kept = kept.as_ref().filter(|_| !progress.unsigned);
                if !progress.answered {
                    return kept.cloned();
                }
                let mut nodes = progress.nodes.clone();
                let mut entries = progress.entries.clone();
                // What has not come, because it is still to come or did not, is shown as the cache kept it.
                if let Some((kept_nodes, kept_entries)) = kept.filter(|_| !progress.whole()) {
                    let known: BTreeSet<&str> =
                        nodes.iter().map(|node| node.key.as_str()).collect();
                    let tail: Vec<TreeNode> = (kept_nodes.iter())
                        .filter(|node| !known.contains(node.key.as_str()))
                        .cloned()
                        .collect();
                    nodes.extend(tail);
                    let known: BTreeSet<ItemId> =
                        entries.iter().map(|entry| entry.item.id).collect();
                    let tail: Vec<Listed> = (kept_entries.iter())
                        .filter(|entry| !known.contains(&entry.item.id))
                        .cloned()
                        .collect();
                    entries.extend(tail);
                }
                // A node that failed before it listed anything is not listed.
                if progress.failed.is_some() && nodes.is_empty() && entries.is_empty() {
                    return None;
                }
                Some((nodes, entries))
            })
            .collect()
    }
}

/// A node shown whose trees have more to list (E3).
struct Further {
    pending: PendingNode,
    /// Whether the surface came near the end of what was listed and a source has not answered the next page yet: it
    /// is asked again as time goes by.
    wanted: bool,
}

/// How far a node of a source's tree has been listed: what it listed so far, where it goes on, and why it stopped
/// when it failed.
#[derive(Debug, Default)]
struct Progress {
    nodes: Vec<TreeNode>,
    entries: Vec<Listed>,
    next: Next,
    /// Whether its tree answered a page.
    answered: bool,
    failed: Option<String>,
    /// Whether it stopped at [`ENTRIES`] child nodes or entries while its tree had more.
    cut: bool,
    /// Whether an entry is listed without the forms its source could not give just now: such a listing is shown and
    /// not kept, so that the cache does not hold an entry that cannot be played because its source faltered.
    lacking: bool,
    /// Whether its tree answered that the account it was asked for needs a sign-in: what the cache kept of the
    /// account's tree is then not shown in its place, as it is while a source is out of reach.
    unsigned: bool,
}

/// The page of a node that its tree is asked next: the roots, or a node's child nodes and then its entries, each
/// from where the last page left off.
#[derive(Debug, Default, Clone, PartialEq)]
enum Next {
    #[default]
    First,
    Nodes(String),
    Entries(Option<String>),
    Done,
}

impl Progress {
    /// Whether it has what is shown when a node opens: all of it, a page of it, or a failure.
    fn ready(&self) -> bool {
        self.failed.is_some()
            || self.next == Next::Done
            || self.nodes.len() + self.entries.len() >= ENTRIES_AT_ONCE as usize
    }

    /// Whether its tree has more to list.
    fn more(&self) -> bool {
        self.failed.is_none() && self.next != Next::Done
    }

    /// Whether its tree listed all it lists: all of it, or as much of it as is listed.
    fn whole(&self) -> bool {
        self.failed.is_none() && self.next == Next::Done
    }

    /// Whether it is all the node has: listed whole, and not cut short at [`ENTRIES`].
    fn complete(&self) -> bool {
        self.whole() && !self.cut
    }
}

/// What a tree listed below a node: its child nodes and its entries.
type Below = (Vec<TreeNode>, Vec<Listed>);

/// Why a source did not list the entries of a container.
enum Listing {
    /// It answered `timeout`: its answer is on its way.
    Wait,
    Failed(String),
}

/// How many entries are asked of a source at once.
const ENTRIES_AT_ONCE: u32 = 100;

/// The entries a source lists in the pages that `pages` asks for, of a container or of a node of its tree, at most
/// [`ENTRIES`], as the core's items, each with its identifier at the source; or why the source could not list them.
/// `what` names what they are the entries of in what is said. An entry whose forms the source cannot give is listed without
/// them, so that its key says that it cannot be played, as an item of the configuration's would; `said` gets one
/// line for all of them. A source whose service asks to wait while the forms are asked has not listed: the listing
/// waits, as for a page.
///
/// The forms of every playable entry are asked as they are listed, one call each: a source answers them from what it
/// has just listed or from its own disk (the radio source keeps the stations of the pages it listed, the local files
/// source reads the file's name), not by asking a service again for each.
fn entries(
    instance: &mut SourceInstance,
    what: &str,
    account: Option<&str>,
    said: &mut Vec<String>,
    counted: bool,
    mut pages: impl FnMut(&mut dyn Source, Page) -> Result<ItemPage, PluginError>,
) -> Result<Vec<Listed>, Listing> {
    let kind = &instance.instance.plugin;
    let source = &mut instance.plugin;
    let budget = &mut instance.budget;
    let mut found = Vec::new();
    let mut cursor = None;
    let mut more = false;
    loop {
        let page = Page {
            cursor: cursor.take(),
            limit: ENTRIES_AT_ONCE,
        };
        if counted {
            budget.spend();
        }
        let listed = pages(source, page).map_err(failed)?;
        let empty = listed.items.is_empty();
        found.extend(listed.items);
        match listed.next {
            Some(next) if !empty && found.len() < ENTRIES => cursor = Some(next),
            Some(_) if !empty => {
                more = true;
                break;
            }
            _ => break,
        }
    }
    if more || found.len() > ENTRIES {
        said.push(format!(
            "{what}: only its first {ENTRIES} entries are listed"
        ));
    }
    found.truncate(ENTRIES);
    let mut lacking = Lacking::default();
    let listed = (found.into_iter())
        .map(|entry| listed_entry(kind, source, entry, account, said, &mut lacking))
        .collect::<Result<Vec<Listed>, PluginError>>()
        .map_err(failed)?;
    lacking.say(said);
    Ok(listed)
}

/// The entries of a page that are listed without forms because their source could not give them: how many, and
/// the first with why, so that the log has one line for a page and not one for each entry.
#[derive(Default)]
struct Lacking {
    count: usize,
    first: Option<String>,
}

impl Lacking {
    fn say(self, said: &mut Vec<String>) -> bool {
        match self.first {
            Some(first) if self.count == 1 => said.push(first),
            Some(first) => said.push(format!(
                "{first}; so for {} entries, which are listed as ones that cannot be played",
                self.count
            )),
            None => {}
        }
        self.count > 0
    }
}

/// An entry of a page that a source listed, with the forms the source gives it. A source whose service asks to
/// wait has no answer for the entry: that is an error, and the page is not listed, since an entry without forms
/// says that it cannot be played, which is not what the source said.
fn listed_entry(
    kind: &Slug,
    source: &mut dyn Source,
    entry: jukelet_plugin_api::types::Item,
    account: Option<&str>,
    said: &mut Vec<String>,
    lacking: &mut Lacking,
) -> Result<Listed, PluginError> {
    let forms = match entry.playable {
        true => match source.forms(entry.external.clone(), account.map(str::to_owned)) {
            Ok(forms) => forms,
            Err(error @ PluginError::RateLimited(_)) => return Err(error),
            // One that answers `timeout` for an entry it has just listed, or otherwise fails, is said and listed as
            // one without forms, so that the list is shown rather than asked for again from its first page.
            Err(error) => {
                lacking.count += 1;
                (lacking.first)
                    .get_or_insert_with(|| format!("entry '{}': {error:?}", entry.external));
                Vec::new()
            }
        },
        false => Vec::new(),
    };
    let forms = (forms.iter()).filter_map(|form| match domain_form(form) {
        Ok(form) => Some(form),
        Err(reason) => {
            said.push(format!("entry '{}': {reason}", entry.external));
            None
        }
    });
    Ok(Listed {
        item: Item {
            id: ItemId::derive(kind, &entry.external),
            title: entry.title,
            forms: forms.collect(),
            item_type: entry.kind.map(item_type),
            has_children: entry.has_children,
            artwork: entry.artwork.is_some(),
            policy: policy(entry.policy),
            ancestors: (entry.ancestors.iter())
                .map(|ancestor| ItemId::derive(kind, ancestor))
                .collect(),
        },
        artwork_url: match entry.artwork {
            Some(PluginArtwork::Url(url)) => Some(url),
            _ => None,
        },
        external: entry.external,
        number: (entry.number).map(|number| (number.disc, number.track)),
        released: entry.released,
        cache_for: entry.cache_for,
    })
}

/// The entries of a container at its source, as [`entries`] lists them. Those that exploration lists, `counted`, are
/// asked within the source's budget (D118), and those that a press to play needs, `for_a_play`, also while the
/// source's service asked to wait: none while it has no request left, which is as an answer of `timeout`; a
/// listing begun asks all its pages, as a container is not listed page by page, and what it took over the budget is
/// paid before the next starts.
fn children(
    instance: &mut SourceInstance,
    external: &str,
    account: Option<&str>,
    said: &mut Vec<String>,
    counted: bool,
    for_a_play: bool,
) -> Result<Vec<Listed>, Listing> {
    if counted && !instance.budget.open() {
        return Err(Listing::Wait);
    }
    let what = format!("container '{external}'");
    // What a press to play needs is not held back by a wait of the service; what the host lists by itself is.
    let before = std::mem::replace(&mut instance.plugin.through, for_a_play);
    let listed = entries(instance, &what, account, said, counted, |source, page| {
        source.children(external.to_owned(), page, account.map(str::to_owned))
    });
    instance.plugin.through = before;
    listed
}

/// The tracks of an artist's albums that a source has not listed yet, for an item that plays: whom they are listed
/// for, under which mode, the artist a press named, and for how long they have been waited for.
struct ArtistAwaited {
    profile: ConfigKey,
    mode: Option<ConfigKey>,
    of: Option<ItemId>,
    waited: Duration,
}

/// The tracks of the albums of the artist of the item `external` at its source (`core.next: artist`, and an artist
/// entered to play): the artist is the item itself where the source describes it as one, and else the first of its
/// ancestors that the source describes so; its albums the first [`ARTIST_ALBUMS`] of its
/// entries that hold entries, as the source lists them, and their entries are listed as a press to play lists a
/// container's. With `first`, those albums are listed only until they hold [`ARTIST_FIRST_TRACKS`] entries. None if
/// no ancestor is an artist.
fn artist_albums(
    instance: &mut SourceInstance,
    external: &str,
    account: Option<&str>,
    said: &mut Vec<String>,
    first: bool,
) -> Result<Option<Vec<Listed>>, Listing> {
    // What follows an item that plays is asked as a press to play asks, also while the service asks to wait.
    let before = std::mem::replace(&mut instance.plugin.through, true);
    let albums = albums_of_the_artist(instance, external, account);
    instance.plugin.through = before;
    let Some(albums) = albums? else {
        return Ok(None);
    };
    // An album that cannot be listed is said and left out: the others still play. An answer on its way is waited
    // for, and with no album listed the artist was not.
    let mut listed = Vec::new();
    let (mut any, mut failed) = (false, None);
    for album in albums {
        match children(instance, &album, account, said, false, true) {
            Ok(entries) => {
                any = true;
                listed.extend(entries);
                if first && listed.len() >= ARTIST_FIRST_TRACKS {
                    break;
                }
            }
            Err(Listing::Wait) => return Err(Listing::Wait),
            Err(Listing::Failed(why)) => {
                said.push(format!("container '{album}' was left out: {why}"));
                failed.get_or_insert(why);
            }
        }
    }
    match failed {
        Some(why) if !any => Err(Listing::Failed(why)),
        _ => Ok(Some(listed)),
    }
}

/// The identifiers of the first albums of the artist of the item `external`, as [`artist_albums`] finds them.
fn albums_of_the_artist(
    instance: &mut SourceInstance,
    external: &str,
    account: Option<&str>,
) -> Result<Option<Vec<String>>, Listing> {
    let whom = || account.map(str::to_owned);
    let source = &mut instance.plugin;
    let described = source.get(external.to_owned(), whom()).map_err(failed)?;
    let is_artist = described.kind == Some(jukelet_plugin_api::types::ItemKind::Artist);
    let mut artist = is_artist.then(|| described.external.clone());
    for ancestor in (described.ancestors.into_iter()).filter(|_| !is_artist) {
        let ancestor = source.get(ancestor, whom()).map_err(failed)?;
        if ancestor.kind == Some(jukelet_plugin_api::types::ItemKind::Artist) {
            artist = Some(ancestor.external);
            break;
        }
    }
    let Some(artist) = artist else {
        return Ok(None);
    };
    let page = Page {
        cursor: None,
        limit: ARTIST_ALBUMS as u32,
    };
    let albums = source.children(artist, page, whom()).map_err(failed)?;
    Ok(Some(
        (albums.items.into_iter())
            .filter(|album| album.has_children)
            .take(ARTIST_ALBUMS)
            .map(|album| album.external)
            .collect(),
    ))
}

/// Why a call that lists failed: a source that answers `timeout` is waited for, and so is one whose service asks to
/// wait no longer than a listing is waited for; a longer wait is said at once, not after the listing gave up.
fn failed(error: PluginError) -> Listing {
    match error {
        PluginError::Timeout => Listing::Wait,
        PluginError::RateLimited(seconds) if u64::from(seconds) <= LISTING_WAIT.as_secs() => {
            Listing::Wait
        }
        PluginError::RateLimited(seconds) => {
            Listing::Failed(format!("its service asks to wait {seconds} s"))
        }
        error => Listing::Failed(format!("{error:?}")),
    }
}

/// What the tree of a source finds below the node with the key `node` for each prefix, page after page within the
/// source's budget (D118), at most [`ENTRIES`] for each, as [`entries`] lists them: true once it has searched, and false
/// for a tree that does not search, as for the top of a tree, which has no entries.
fn prefixed(
    instance: &mut SourceInstance,
    node: Option<&str>,
    account: Option<&str>,
    prefixes: &[String],
    found: &mut [Prefixed],
    said: &mut Vec<String>,
) -> Result<bool, Listing> {
    let Some(key) = node else {
        return Ok(false);
    };
    let kind = instance.instance.plugin.clone();
    for (prefix, found) in prefixes.iter().zip(found) {
        while !found.done {
            if !instance.budget.open() {
                return Err(Listing::Wait);
            }
            let source = &mut instance.plugin;
            let Some(tree) = source.tree() else {
                return Err(Listing::Failed("it offers no tree".into()));
            };
            // A page that is asked costs a request, whatever it answers.
            instance.budget.spend();
            // The cursor stays until a page is answered, so that a page that waits is asked again, not the first.
            let page = Page {
                cursor: found.cursor.clone(),
                limit: ENTRIES_AT_ONCE,
            };
            let listed = match tree.entries_by_prefix(
                key.to_owned(),
                prefix.clone(),
                page,
                account.map(str::to_owned),
            ) {
                Ok(listed) => listed,
                Err(PluginError::NotSupported) => return Ok(false),
                Err(error) => return Err(failed(error)),
            };
            let empty = listed.items.is_empty();
            let mut left = false;
            // A page is taken whole or not at all: one whose forms the service did not give is asked again.
            let mut lacking = Lacking::default();
            let mut fresh = Vec::new();
            for entry in listed.items {
                if found.entries.len() + fresh.len() == ENTRIES {
                    left = true;
                    break;
                }
                let entry = listed_entry(&kind, source, entry, account, said, &mut lacking);
                fresh.push(entry.map_err(failed)?);
            }
            lacking.say(said);
            found.entries.append(&mut fresh);
            match listed.next {
                Some(next) if !empty && found.entries.len() < ENTRIES => found.cursor = Some(next),
                next => {
                    // What a page had beyond the limit, or a further page, is left out.
                    if left || (next.is_some() && !empty) {
                        said.push(format!(
                            "node '{key}': only the first {ENTRIES} entries found for '{prefix}' are listed"
                        ));
                        found.cut = true;
                    }
                    found.done = true;
                }
            }
        }
    }
    Ok(true)
}

/// What the tree of a source has below the node with the key `node`, or the tree's roots for none: at most [`ENTRIES`]
/// child nodes, then at most as many entries, as [`entries`] lists them.
fn page(
    instance: &mut SourceInstance,
    node: Option<&str>,
    account: Option<&str>,
    progress: &mut Progress,
    said: &mut Vec<String>,
) -> Result<(), Listing> {
    // Within the source's budget (D118): nothing is asked while it has no request left, which is as an answer of
    // `timeout`.
    if progress.next == Next::Done {
        return Ok(());
    }
    if !instance.budget.open() {
        return Err(Listing::Wait);
    }
    let kind = instance.instance.plugin.clone();
    let budget = &mut instance.budget;
    let source = &mut instance.plugin;
    let Some(tree) = source.tree() else {
        return Err(Listing::Failed("it offers no tree".into()));
    };
    let named = |node: PluginNode| TreeNode {
        key: node.key,
        name: node.name,
    };
    // A page that is asked costs a request, whatever it answers.
    budget.spend();
    let Some(key) = node else {
        let mut roots = tree.roots(account.map(str::to_owned)).map_err(|error| {
            progress.unsigned |= matches!(error, PluginError::AuthorisationNeeded);
            failed(error)
        })?;
        if roots.len() > ENTRIES {
            said.push(format!("the roots: only the first {ENTRIES} are listed"));
            roots.truncate(ENTRIES);
            progress.cut = true;
        }
        progress.nodes = roots.into_iter().map(named).collect();
        progress.next = Next::Done;
        progress.answered = true;
        return Ok(());
    };
    match progress.next.clone() {
        Next::First | Next::Nodes(_) => {
            let cursor = match &progress.next {
                Next::Nodes(cursor) => Some(cursor.clone()),
                _ => None,
            };
            let page = Page {
                cursor,
                limit: ENTRIES_AT_ONCE,
            };
            let listed = tree
                .child_nodes(key.to_owned(), page, account.map(str::to_owned))
                .map_err(|error| {
                    progress.unsigned |= matches!(error, PluginError::AuthorisationNeeded);
                    failed(error)
                })?;
            let empty = listed.nodes.is_empty();
            progress.nodes.extend(listed.nodes.into_iter().map(named));
            let left = progress.nodes.len() > ENTRIES;
            progress.next = match listed.next {
                Some(next) if !empty && progress.nodes.len() < ENTRIES => Next::Nodes(next),
                next => {
                    // What a page had beyond the limit, or a further page, is left out.
                    if left || (next.is_some() && !empty) {
                        said.push(format!(
                            "node '{key}': only its first {ENTRIES} child nodes are listed"
                        ));
                        progress.cut = true;
                    }
                    Next::Entries(None)
                }
            };
            progress.nodes.truncate(ENTRIES);
        }
        Next::Entries(cursor) => {
            let page = Page {
                cursor,
                limit: ENTRIES_AT_ONCE,
            };
            let listed = tree
                .entries(key.to_owned(), page, account.map(str::to_owned))
                .map_err(|error| {
                    progress.unsigned |= matches!(error, PluginError::AuthorisationNeeded);
                    failed(error)
                })?;
            let empty = listed.items.is_empty();
            let mut left = false;
            // A page is taken whole or not at all: one whose forms the service did not give is asked again.
            let mut lacking = Lacking::default();
            let mut fresh = Vec::new();
            for entry in listed.items {
                if progress.entries.len() + fresh.len() == ENTRIES {
                    left = true;
                    break;
                }
                let entry = listed_entry(&kind, source, entry, account, said, &mut lacking);
                fresh.push(entry.map_err(|error| {
                    progress.unsigned |= matches!(error, PluginError::AuthorisationNeeded);
                    failed(error)
                })?);
            }
            progress.lacking |= lacking.say(said);
            progress.entries.append(&mut fresh);
            progress.next = match listed.next {
                Some(next) if !empty && progress.entries.len() < ENTRIES => {
                    Next::Entries(Some(next))
                }
                next => {
                    // What a page had beyond the limit, or a further page, is left out.
                    if left || (next.is_some() && !empty) {
                        said.push(format!(
                            "node '{key}': only its first {ENTRIES} entries are listed"
                        ));
                        progress.cut = true;
                    }
                    Next::Done
                }
            };
        }
        Next::Done => {}
    }
    progress.answered = true;
    Ok(())
}

/// An entry and where it is at its source.
type At = (ItemId, String);

/// The seasons of a series' recipe (D64): each entry of its container that is itself a container is a season of its
/// own entries, and the entries that are not containers are a season of the container's, first; a container without
/// containers in it is one season. Containers within a season are not entries. Each comes with where its entries are
/// at the source.
fn seasons(
    instance: &mut SourceInstance,
    from: &ItemAtSource,
    account: Option<&str>,
    name: &str,
    said: &mut Vec<String>,
) -> Result<(Vec<ListedSeason>, Vec<At>), Listing> {
    let top = children(instance, &from.external, account, said, false, false)?;
    let mut at = Vec::new();
    let mut seasons = Vec::new();
    let season =
        |item: ItemId, title: String, listed: Vec<Listed>, at: &mut Vec<(ItemId, String)>| {
            let entries = (listed.into_iter())
                .map(|entry| {
                    at.push((entry.item.id, entry.external));
                    ListedEntry {
                        item: entry.item,
                        number: entry.number,
                        released: entry.released,
                    }
                })
                .collect();
            ListedSeason {
                item,
                title,
                entries,
            }
        };
    let (containers, loose): (Vec<Listed>, Vec<Listed>) =
        top.into_iter().partition(|entry| entry.item.has_children);
    if !loose.is_empty() || containers.is_empty() {
        seasons.push(season(from.id, name.to_owned(), loose, &mut at));
    }
    for container in containers {
        let (inner, deeper): (Vec<Listed>, Vec<Listed>) =
            (children(instance, &container.external, account, said, false, false)?)
                .into_iter()
                .partition(|entry| !entry.item.has_children);
        // A container in a season, such as the folder of one disc, is not an episode: it is left out, and said.
        said.extend(deeper.iter().map(|entry| {
            format!(
                "container '{}' is in the season '{}' and is not an entry of the series",
                entry.external, container.item.title
            )
        }));
        seasons.push(season(
            container.item.id,
            container.item.title,
            inner,
            &mut at,
        ));
    }
    Ok((seasons, at))
}

/// A span of time as the log says it, in its largest unit and the next: `3 days 4 h`, `2 h 5 min`, `40 s`,
/// `400 ms`.
fn span(ms: u64) -> String {
    let seconds = ms / 1000;
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) if seconds == 0 => format!("{ms} ms"),
        (0, 0, 0) => format!("{seconds} s"),
        (0, 0, _) => format!("{minutes} min {} s", seconds % 60),
        (0, _, _) => format!("{hours} h {minutes} min"),
        (1, _, _) => format!("1 day {hours} h"),
        _ => format!("{days} days {hours} h"),
    }
}

/// What a source asks of how an item is played and shown, as the core takes it.
fn policy(policy: jukelet_plugin_api::types::ContentPolicy) -> jukelet_domain::item::Policy {
    jukelet_domain::item::Policy {
        no_overlap: policy.no_overlap,
        no_alarm: policy.no_alarm,
        metadata_required: policy.metadata_required,
        artwork_as_given: policy.artwork_as_given,
    }
}

/// What came of asking a source what an item is: an answer for the core, with why the item could not be had if it
/// could not, or nothing yet.
enum Asked {
    Answered(Option<Refusal>),
    Waiting,
}

/// Why a press on an item its source could not say is refused, as a press on an item the node knows would be: its
/// service away, asking to wait or not answering in time, as offline; an account to sign in, as such. None where the
/// source said it does not have the item, or failed otherwise: the item is refused as one the node does not know.
fn refusal_of(error: &PluginError, source: &ConfigKey) -> Option<Refusal> {
    match error {
        PluginError::Unreachable(_)
        | PluginError::DeviceGone
        | PluginError::Timeout
        | PluginError::RateLimited(_) => Some(Refusal::Offline),
        // The core names the account to sign in, as it does for an item it knows.
        PluginError::AuthorisationNeeded => Some(Refusal::AuthorisationNeeded {
            source: source.clone(),
            account: None,
        }),
        _ => None,
    }
}

/// A moment in seconds since 1970 in UTC; one before 1970 is negative.
fn unix_seconds(at: SystemTime) -> i64 {
    match at.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

/// The time of day by the machine's clock, as the standard library says it. In a browser the standard library has
/// no clock, so it is read through `web_time`, which on other systems is the standard library's own.
fn wall() -> SystemTime {
    let since = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default();
    SystemTime::UNIX_EPOCH + since
}
