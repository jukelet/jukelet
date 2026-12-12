//! The boundary of the linked plugins (F-PLG-4, ADR 0004): a panic in a call of a plugin instance, in making it or in
//! dropping it is caught there, and an instance that panicked in a call is dropped and asked nothing more. Its call is
//! answered as one that failed, and so is every later call, without the plugin. At the next [`Node::pump`] the node
//! says so in its log, once, with the call and what the panic said, and takes what the instance had for gone: the
//! devices of an output or a surface detach, and the items of a source are unavailable. An instance that panics while
//! it is made fails the same way, and the node runs without it.
//!
//! The node makes a source, an output, a surface or an integration that failed anew after a wait
//! ([`Node::make_anew`]): a second at first, twice as long after each failure that follows within ten minutes, up to
//! five minutes. One that failed five times within ten minutes is not made anew until the node starts again or the
//! configuration changes it, as it would only fail again; [`Node::overview`] names it, as it names one that waits.
//! The devices of an output that were left playing what Jukelet played when it failed are stopped by the instance made
//! anew as soon as it finds them: nothing else stops a stream that goes on while the node takes the speaker for
//! silent.
//!
//! Why nothing more: a panic stops a call wherever it is, and what the instance holds may be half changed, as a queue
//! of requests with one taken and its answer not yet kept. Called again, the instance would work on that, and could
//! misbehave in a way that looks like the device's or the service's, or panic again; only the instance made anew is
//! known to be whole. `catch_unwind` asks for a closure that is unwind safe, and a call through `&mut` into a plugin is
//! not, as the compiler cannot tell what the plugin keeps: `AssertUnwindSafe` says that the node sees to that, and it
//! does by never calling the instance again. What the assertion still hides is what the instance shares with others:
//! state behind a `RefCell` or an `Rc`, which a panic does not poison, or a `Mutex`, which it does, that another
//! instance of the plugin or the program that made it holds too, as a program that polls its devices beside the node
//! does; and reports of a call the instance did not finish, which it may have put in the node's queue. The node drops
//! the reports, as it drops those of an instance that is gone; what others see of shared state is theirs to check.
//!
//! A program that calls an instance itself, outside the node, as one that polls the devices of its plugins, makes
//! those calls through the instance's [`Fuse`], which the node hands it with the instance
//! ([`Plugins::fused_output`](super::Plugins::fused_output)): a panic there is caught, and the instance fails as if it
//! had panicked in a call of the node.
//!
//! This holds only where a panic unwinds. A build with `panic = "abort"` ends the program at a plugin's panic, as
//! WebAssembly in a browser (`wasm32-unknown-unknown`) does, whose Rust aborts on every panic.
//!
//! An instance that a program makes on a thread of its own ([`Apart`](super::Apart)) fails the same way when a call
//! does not answer within its deadline, and so does one whose making or whose call panics on that thread: the fuse
//! says why, and the node takes it as it takes a panic here. An instance that the program makes in place, on the node's
//! thread, holds the node until a call that hangs returns.

use super::{Node, Plugins, SourceInstance, new_output, new_surface};
use crate::caller::Caller;
use crate::watch;
use jukelet_api::audit::Audited;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::node::{FailedInstance, InstanceKind, RestartPlugin};
use jukelet_core::Input;
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_api::output::{Clip, Device as OutputDevice, Output, Overlay, PlayRequest};
use jukelet_plugin_api::source::{AccountState, AuthBegun, AuthError, SignedIn, Source};
use jukelet_plugin_api::surface::{Device as SurfaceDevice, Image, Surface};
use jukelet_plugin_api::tree_provider::{Node as PluginNode, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    AccountId, Error as PluginError, ExternalId, Item as PluginItem, ItemKind, ItemPage, Page,
    Picture, PlayableForm,
};
use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// What a call of an instance that failed is answered, now and later, without the plugin.
pub(super) const FAILED: &str = "the plugin failed and is asked nothing until it is made anew";

pub(super) fn failed() -> PluginError {
    PluginError::Other(FAILED.into())
}

/// Whether a line of the log only says that a call met an instance that failed, as one that a call of the node logs
/// with the error it was answered: the failure is said once, when the node contains it, and not again by every call
/// that met it.
pub(super) fn repeats_a_failure(line: &str) -> bool {
    line.contains(FAILED)
}

/// The call of a failure of an instance that panicked while it was made.
const MAKING: &str = "making";
/// The call of a failure of an instance that the program could not make anew, for a reason it gave.
const REMAKING: &str = "remaking";
/// The call of a failure of an instance that could not be given a thread of its own.
const THREAD: &str = "thread";

/// How many characters of what happened to an instance `node.overview` says at most; the log says all of it.
const SHOWN_AT_MOST: usize = 500;

/// What `node.overview` says to an integration in place of what happened to an instance.
pub(super) const NOT_SHOWN: &str = "not shown to an integration";

/// What happened to an instance as `node.overview` says it: as the log says it, without what grants access to an
/// address ([`jukelet_plugin_api::log::text`]), and cut to [`SHOWN_AT_MOST`] characters and `…`, as a panic may say
/// anything at any length.
fn shown(happened: &str) -> String {
    let shown = jukelet_plugin_api::log::text(happened);
    match shown.char_indices().nth(SHOWN_AT_MOST) {
        Some((end, _)) => format!("{}…", &shown[..end]),
        None => shown,
    }
}

/// The call, for the watchdog, that drops an instance: a plugin may let go of a device or a connection there, and take
/// its time.
const DROP: &str = "drop";

/// What the program keeps of sign-ins, for the watchdog.
const SIGN_INS: &str = "what the program keeps of sign-ins";

/// Why an instance failed: the call it failed in, by its name in the contract or as the program names its own, and
/// how.
pub(super) struct Failure {
    call: &'static str,
    how: How,
}

/// How an instance failed.
enum How {
    /// What a panic said, or the reason the program gave why it could not make the instance anew.
    Said(String),
    /// It did not answer within this deadline, on a thread of its own.
    Unanswered(Duration),
    /// Its thread ended without an answer.
    Lost,
}

impl Failure {
    /// A panic in `call`, which said `said`.
    pub(super) fn panicked(call: &'static str, said: String) -> Self {
        let how = How::Said(said);
        Self { call, how }
    }

    /// A panic while the instance was made.
    pub(super) fn panicked_while_made(said: String) -> Self {
        Self::panicked(MAKING, said)
    }

    /// No answer of `call` within `deadline`.
    pub(super) fn unanswered(call: &'static str, deadline: Duration) -> Self {
        let how = How::Unanswered(deadline);
        Self { call, how }
    }

    /// No instance made within `deadline`.
    pub(super) fn unanswered_while_made(deadline: Duration) -> Self {
        Self::unanswered(MAKING, deadline)
    }

    /// The thread of the instance ended without answering `call`.
    pub(super) fn lost(call: &'static str) -> Self {
        let how = How::Lost;
        Self { call, how }
    }

    /// The thread of the instance ended without saying whether it made the instance.
    pub(super) fn lost_while_made() -> Self {
        Self::lost(MAKING)
    }

    /// No thread for the instance, for the reason the system gave.
    pub(super) fn without_thread(reason: String) -> Self {
        Self::panicked(THREAD, reason)
    }

    /// What happened to the instance, for the log: where it panicked and what the panic said, where it did not answer
    /// in time, or why the program could not make it anew.
    pub(super) fn happened(&self) -> String {
        match (self.call, &self.how) {
            (MAKING, How::Said(said)) => format!("panicked while it was made: {said}"),
            (REMAKING, How::Said(said)) => format!("could not be made anew: {said}"),
            (THREAD, How::Said(said)) => {
                format!("could not be given a thread of its own: {said}")
            }
            (call, How::Said(said)) => format!("panicked in {call}: {said}"),
            (MAKING, How::Unanswered(deadline)) => {
                format!("was not made within {}", within(*deadline))
            }
            (call, How::Unanswered(deadline)) => {
                format!("did not answer within {} in {call}", within(*deadline))
            }
            (MAKING, How::Lost) => "lost its thread while it was made".to_owned(),
            (call, How::Lost) => format!("lost its thread in {call}"),
        }
    }

    /// The failure with what it said passed through `scrub`, as what a plugin said may hold a secret.
    pub(super) fn scrubbed(self, scrub: impl FnOnce(String) -> String) -> Self {
        let how = match self.how {
            How::Said(said) => How::Said(scrub(said)),
            how => how,
        };
        Self { how, ..self }
    }

    /// What the log says of `what`, an instance that the configuration let go and that failed before, or in a call
    /// that let it go, as stopping what its devices played.
    pub(super) fn let_go(self, what: &str) -> String {
        format!("{what} {}; the configuration let it go", self.happened())
    }
}

/// Whether an instance failed, which the node and the program that made it share: a panic in a call of either blows
/// it, and the instance is asked nothing more by either; so does a call that is not answered in time, of an instance
/// on a thread of its own ([`Apart`](super::Apart)). It also names the instance, for the watchdog that names a call
/// that holds the node ([`crate::watch`]).
#[derive(Clone, Default)]
pub struct Fuse(Rc<Fused>);

#[derive(Default)]
struct Fused {
    blown: RefCell<Blown>,
    /// The instance, as the log names it.
    what: RefCell<Arc<str>>,
    /// What became of an instance on a thread of its own as it was let go, when that went wrong, until the node takes
    /// it.
    dropped: RefCell<Option<Dropped>>,
}

/// How letting go of an instance on a thread of its own went wrong.
enum Dropped {
    /// It panicked as it was dropped there, and said this.
    Panicked(String),
    /// Its thread did not drop it within this deadline.
    Unanswered(Duration),
}

#[derive(Default)]
enum Blown {
    #[default]
    No,
    /// Why, until the node takes it to say it.
    Yes(Option<Failure>),
}

impl Fuse {
    /// Makes `call`, a call of the program's own on the instance, as one that polls its devices (`call` names it in
    /// the log), as the node makes its calls: none if the instance failed, here or in the node, or panics in this
    /// call. The node drops the instance at its next step, says why and takes what it had for gone, as for a panic
    /// in a call of its own; the program's own hand on the instance is let go with it.
    pub fn call<R>(&self, call: &'static str, make: impl FnOnce() -> R) -> Option<R> {
        if self.blown() {
            return None;
        }
        // Not called again after a panic, here or by the node (see the module).
        let what = self.what();
        match watch::during(&what, call, || catch_unwind(AssertUnwindSafe(make))) {
            Ok(answer) => Some(answer),
            Err(payload) => {
                self.blow(call, &*payload);
                quietly(move || drop(payload));
                None
            }
        }
    }

    /// Names the instance as the log names it.
    pub(super) fn name(&self, what: Arc<str>) {
        *self.0.what.borrow_mut() = what;
    }

    /// The instance, as the log names it.
    pub(super) fn what(&self) -> Arc<str> {
        self.0.what.borrow().clone()
    }

    /// Whether the instance failed: it is asked nothing until the node makes it anew, with a new fuse.
    pub fn blown(&self) -> bool {
        matches!(*self.0.blown.borrow(), Blown::Yes(_))
    }

    fn blow(&self, call: &'static str, payload: &(dyn Any + Send)) {
        self.fail(Failure::panicked(call, said(payload)));
    }

    /// Blows the fuse for `failure`, unless it is blown already: the first failure is the one said.
    pub(super) fn fail(&self, failure: Failure) {
        let mut blown = self.0.blown.borrow_mut();
        if matches!(*blown, Blown::No) {
            *blown = Blown::Yes(Some(failure));
        }
    }

    /// Whether the instance failed and the node has not said why yet.
    fn pending(&self) -> bool {
        matches!(*self.0.blown.borrow(), Blown::Yes(Some(_)))
    }

    /// Why the instance failed, once, so that the node says it once.
    pub(super) fn take(&self) -> Option<Failure> {
        match &mut *self.0.blown.borrow_mut() {
            Blown::Yes(failure) => failure.take(),
            Blown::No => None,
        }
    }

    /// Notes that the instance panicked on its thread as it was let go, and what it said.
    pub(super) fn dropped_panicked(&self, said: String) {
        *self.0.dropped.borrow_mut() = Some(Dropped::Panicked(said));
    }

    /// Notes that the instance's thread did not let it go within `deadline`.
    pub(super) fn dropped_unanswered(&self, deadline: Duration) {
        *self.0.dropped.borrow_mut() = Some(Dropped::Unanswered(deadline));
    }

    /// What went wrong as the instance was let go on its thread, once.
    fn take_dropped(&self) -> Option<Dropped> {
        self.0.dropped.borrow_mut().take()
    }
}

/// A plugin instance behind the boundary.
pub(super) struct Contained<P: ?Sized> {
    /// The instance; none once it failed and the node let it go.
    plugin: Option<Box<P>>,
    fuse: Fuse,
}

impl<P: ?Sized> Contained<P> {
    fn new(plugin: Box<P>, fuse: Fuse) -> Self {
        Self {
            plugin: Some(plugin),
            fuse,
        }
    }

    /// Whether the instance panicked in a call, of the node or of the program: it is asked nothing until the node
    /// makes it anew.
    pub(super) fn failed(&self) -> bool {
        self.plugin.is_none() || self.fuse.blown()
    }

    /// Why the instance failed, once, so that the node says it once. The instance is let go, if it was not yet: one
    /// that panicked in a call of the program is still here until then.
    pub(super) fn take_failure(&mut self) -> Option<Failure> {
        let failure = self.fuse.take()?;
        self.let_go();
        Some(failure)
    }

    /// Drops the instance now, so that what it holds, as a device that only one instance can open, is let go; a
    /// panic in its drop is let go as well, as nothing of the node depends on it, and so is a thread of its own that
    /// does not drop it in time. What went wrong on such a thread is kept for the node to say ([`Self::dropped`]).
    fn let_go(&mut self) {
        let Some(plugin) = self.plugin.take() else {
            return;
        };
        watch::during(&self.fuse.what(), DROP, || quietly(move || drop(plugin)));
    }

    /// What went wrong as the instance, which failed, was let go on its thread, once, as the log says it: it panicked
    /// there, or its thread did not drop it within the deadline. Nothing while its failure is not taken yet, so that
    /// the log says this after the failure: an instance may fail in a call that the node makes as it says another's.
    pub(super) fn dropped(&self) -> Option<String> {
        if self.fuse.pending() {
            return None;
        }
        let happened = match self.fuse.take_dropped()? {
            Dropped::Panicked(said) => format!("panicked as it was let go after it failed: {said}"),
            Dropped::Unanswered(deadline) => format!(
                "did not let go within {} after it failed, and is left to end by itself",
                within(deadline)
            ),
        };
        Some(format!("{} {happened}", self.fuse.what()))
    }

    /// Drops the instance as the configuration lets it go, and says what went wrong, if something did, for the log
    /// after the instance's name: a panic in its drop and what it said, or a thread of its own that did not drop it in
    /// time. The instance is gone either way, but one that panics there may panic elsewhere too.
    pub(super) fn release(&mut self) -> Option<String> {
        let plugin = self.plugin.take()?;
        let dropping = || catch_unwind(AssertUnwindSafe(move || drop(plugin)));
        match watch::during(&self.fuse.what(), DROP, dropping) {
            Ok(()) => match self.fuse.take_dropped()? {
                Dropped::Panicked(said) => Some(panicked_as_let_go(&said)),
                Dropped::Unanswered(deadline) => Some(format!(
                    "did not let go within {} as the configuration let it go, and is left to end by itself",
                    within(deadline)
                )),
            },
            Err(payload) => {
                let said = said(&*payload);
                quietly(move || drop(payload));
                Some(panicked_as_let_go(&said))
            }
        }
    }

    /// Makes the call `call`, by its name in the contract, of the instance. None if the instance failed before, or
    /// panics in this call: it is then dropped, and the failure kept for the node.
    fn call<R>(&mut self, call: &'static str, make: impl FnOnce(&mut P) -> R) -> Option<R> {
        if self.fuse.blown() {
            self.let_go();
            return None;
        }
        let plugin = self.plugin.as_deref_mut()?;
        // The instance is never called again after a panic, so nothing of it is seen half changed (see the module).
        let what = self.fuse.what();
        match watch::during(&what, call, || {
            catch_unwind(AssertUnwindSafe(|| make(plugin)))
        }) {
            // An instance on a thread of its own that panicked there or did not answer in time blew the fuse.
            Ok(_) if self.fuse.blown() => {
                self.let_go();
                None
            }
            Ok(answer) => Some(answer),
            Err(payload) => {
                self.fuse.blow(call, &*payload);
                quietly(move || drop(payload));
                self.let_go();
                None
            }
        }
    }

    /// A call that answers with an error of the contract: one of an instance that failed answers that it failed.
    fn ask<T>(
        &mut self,
        call: &'static str,
        make: impl FnOnce(&mut P) -> Result<T, PluginError>,
    ) -> Result<T, PluginError> {
        self.call(call, make).unwrap_or_else(|| Err(failed()))
    }
}

/// An instance is dropped when the configuration no longer has it, and with the node; a panic in its drop is let go,
/// as the instance is gone either way. The program's panic hook still prints it.
impl<P: ?Sized> Drop for Contained<P> {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// Makes an instance with `make`, which asks the program's plugins for it and hands the program `fuse` if it calls
/// the instance itself, and names it `what`, as the log names it. A reason the program gives why there is none, as a
/// plugin it does not have or settings the plugin refuses, is a mistake of the configuration and is answered. A panic
/// is the plugin's fault, which the household cannot mend in its configuration: the instance is made as one that
/// failed, which the node says at its next step and makes anew after a wait, and the node runs without it meanwhile.
pub(super) fn made<P: ?Sized>(
    fuse: Fuse,
    what: String,
    make: impl FnOnce(&Fuse) -> Result<Box<P>, String>,
) -> Result<Contained<P>, String> {
    let what: Arc<str> = what.into();
    fuse.name(what.clone());
    let making = || catch_unwind(AssertUnwindSafe(|| make(&fuse)));
    match watch::during(&what, "making", making) {
        Ok(made) => made.map(|plugin| Contained::new(plugin, fuse)),
        Err(payload) => {
            let said = said(&*payload);
            quietly(move || drop(payload));
            fuse.fail(Failure::panicked_while_made(said));
            Ok(Contained { plugin: None, fuse })
        }
    }
}

/// What the program keeps of sign-ins, behind the boundary: it may call plugins to say whose tokens they are, and a
/// panic there is answered as a reason why it cannot be read or changed now, as any other.
pub(super) struct Guarded(pub(super) Box<dyn super::KeptSignIns>);

impl super::KeptSignIns for Guarded {
    fn kept(&self) -> Result<Vec<super::KeptSignIn>, String> {
        guarded("kept-sign-ins.kept", || self.0.kept())
    }

    fn forget(&self, source: &str, account: &str) -> Result<bool, String> {
        guarded("kept-sign-ins.forget", || self.0.forget(source, account))
    }
}

/// Runs `run`, the call `call` of what the program keeps of sign-ins, and answers a panic in it as an error that says
/// what the panic said.
fn guarded<T>(call: &'static str, run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    match watch::during(&Arc::from(SIGN_INS), call, || {
        catch_unwind(AssertUnwindSafe(run))
    }) {
        Ok(answer) => answer,
        Err(payload) => {
            let said = said(&*payload);
            quietly(move || drop(payload));
            Err(format!("it panicked: {said}"))
        }
    }
}

/// Runs `run` and lets a panic in it go. What the panic carries is forgotten rather than dropped, as dropping it could
/// panic again.
pub(super) fn quietly(run: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(run)) {
        std::mem::forget(payload);
    }
}

/// What a panic said: its message, which `panic!` gives as text; a panic that carries something else said nothing.
pub(super) fn said(payload: &(dyn Any + Send)) -> String {
    match (
        payload.downcast_ref::<&str>(),
        payload.downcast_ref::<String>(),
    ) {
        (Some(said), _) => (*said).to_owned(),
        (_, Some(said)) => said.clone(),
        _ => "it said nothing in words".to_owned(),
    }
}

impl Output for Contained<dyn Output> {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, PluginError> {
        self.ask("output.devices", |output| output.devices())
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), PluginError> {
        self.ask("output.play", |output| output.play(device, request))
    }

    fn stop(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.stop", |output| output.stop(device))
    }

    fn pause(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.pause", |output| output.pause(device))
    }

    fn resume(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.resume", |output| output.resume(device))
    }

    fn announce(
        &mut self,
        device: String,
        clip: Clip,
        strategy: Overlay,
    ) -> Result<(), PluginError> {
        self.ask("output.announce", |output| {
            output.announce(device, clip, strategy)
        })
    }

    fn volume(&mut self, device: String) -> Result<u8, PluginError> {
        self.ask("output.volume", |output| output.volume(device))
    }

    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), PluginError> {
        self.ask("output.set-volume", |output| {
            output.set_volume(device, percent)
        })
    }

    fn join(&mut self, device: String, coordinator: String) -> Result<(), PluginError> {
        self.ask("output.join", |output| output.join(device, coordinator))
    }

    fn leave(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.leave", |output| output.leave(device))
    }
}

impl Integration for Contained<dyn Integration> {
    fn changed(&mut self, event: String) {
        self.call("integration.changed", |integration| {
            integration.changed(event)
        });
    }

    fn answered(&mut self, request: u64, answer: Result<String, String>) {
        self.call("integration.answered", |integration| {
            integration.answered(request, answer)
        });
    }

    fn poll(&mut self) {
        self.call("integration.poll", |integration| integration.poll());
    }
}

impl Surface for Contained<dyn Surface> {
    fn devices(&mut self) -> Result<Vec<SurfaceDevice>, PluginError> {
        self.ask("surface.devices", |surface| surface.devices())
    }

    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), PluginError> {
        self.ask("surface.set-key-image", |surface| {
            surface.set_key_image(device, row, column, image)
        })
    }

    fn clear(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("surface.clear", |surface| surface.clear(device))
    }

    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), PluginError> {
        self.ask("surface.set-brightness", |surface| {
            surface.set_brightness(device, percent)
        })
    }
}

impl Source for Contained<dyn Source> {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<PluginItem>, PluginError> {
        self.ask("source.roots", |source| source.roots(account))
    }

    fn get(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<PluginItem, PluginError> {
        self.ask("source.get", |source| source.get(id, account))
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, PluginError> {
        self.ask("source.children", |source| {
            source.children(id, page, account)
        })
    }

    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Vec<PlayableForm>, PluginError> {
        self.ask("source.forms", |source| source.forms(id, account))
    }

    fn artwork(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Picture, PluginError> {
        self.ask("source.artwork", |source| source.artwork(id, account))
    }

    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, PluginError> {
        self.ask("source.search", |source| {
            source.search(query, kinds, page, account)
        })
    }

    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<AccountId>,
    ) -> Result<(), PluginError> {
        self.ask("source.set-favourite", |source| {
            source.set_favourite(id, favourite, account)
        })
    }

    fn accounts(&mut self) -> Result<Vec<AccountState>, PluginError> {
        self.ask("source.accounts", |source| source.accounts())
    }

    fn redirect_address(&mut self) -> Result<Option<String>, PluginError> {
        self.ask("source.redirect-address", |source| {
            source.redirect_address()
        })
    }

    fn begin_auth(&mut self, account: AccountId, state: String) -> Result<AuthBegun, PluginError> {
        self.ask("source.begin-auth", |source| {
            source.begin_auth(account, state)
        })
    }

    fn continue_auth(&mut self, account: AccountId, input: String) -> Result<SignedIn, AuthError> {
        (self.call("source.continue-auth", |source| {
            source.continue_auth(account, input)
        }))
        .unwrap_or_else(|| Err(AuthError::Failed(failed())))
    }

    fn end_auth(&mut self, account: AccountId) -> Result<(), PluginError> {
        self.ask("source.end-auth", |source| source.end_auth(account))
    }

    /// The source's tree, through the boundary too. A source that failed keeps its tree, so that what is asked of the
    /// tree is answered that the source failed, not that it has no tree.
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        match self.call("source.tree", |source| source.tree().is_some()) {
            Some(false) => None,
            Some(true) | None => Some(self),
        }
    }
}

impl TreeProvider for Contained<dyn Source> {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<PluginNode>, PluginError> {
        self.ask("tree-provider.roots", |source| {
            (source.tree()).map_or(Err(PluginError::NotSupported), |tree| tree.roots(account))
        })
    }

    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<NodePage, PluginError> {
        self.ask("tree-provider.child-nodes", |source| {
            (source.tree()).map_or(Err(PluginError::NotSupported), |tree| {
                tree.child_nodes(key, page, account)
            })
        })
    }

    fn entries(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, PluginError> {
        self.ask("tree-provider.entries", |source| {
            (source.tree()).map_or(Err(PluginError::NotSupported), |tree| {
                tree.entries(key, page, account)
            })
        })
    }

    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, PluginError> {
        self.ask("tree-provider.entries-by-prefix", |source| {
            (source.tree()).map_or(Err(PluginError::NotSupported), |tree| {
                tree.entries_by_prefix(key, prefix, page, account)
            })
        })
    }
}

/// How long the node waits to make anew an instance that did not fail within [`WINDOW`] before.
const FIRST_WAIT: Duration = Duration::from_secs(1);
/// The longest it waits: each failure within [`WINDOW`] of the one before doubles the wait, up to this.
const LONGEST_WAIT: Duration = Duration::from_secs(5 * 60);
/// How many failures within [`WINDOW`] make the node give an instance up until the configuration changes it or the
/// node starts again.
const TIMES: usize = 5;
/// The time within which the failures of an instance count together.
const WINDOW: Duration = Duration::from_secs(10 * 60);

/// An instance of the configuration that failed: a source by its key, an output or a surface by the number of the
/// instance the node made last, which a change of the configuration that keeps the instance keeps too.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Named {
    Source(ConfigKey),
    Output(usize),
    Surface(usize),
    Integration(ConfigKey),
}

/// The failures of an instance and when it is made anew. It is kept until the instance has run for [`WINDOW`] without
/// failing, the configuration changes it or the node starts again.
#[derive(Debug, Default)]
pub(super) struct Restarts {
    /// When it failed within [`WINDOW`] of its last failure, in the node's time, the earliest first.
    failed_at: VecDeque<Duration>,
    /// How long it waited after its last failure.
    wait: Duration,
    /// When it is made anew, while it waits for that.
    pub(super) due: Option<Duration>,
    /// Whether it failed [`TIMES`] times within [`WINDOW`] and is not made anew.
    pub(super) disabled: bool,
    /// What happened to it last.
    pub(super) last: String,
}

impl Restarts {
    /// Notes a failure at `now`, in the node's time, and says how long until the instance is made anew: none if it
    /// failed too often.
    fn failed(&mut self, now: Duration, happened: String) -> Option<Duration> {
        while (self.failed_at.front()).is_some_and(|at| now.saturating_sub(*at) >= WINDOW) {
            self.failed_at.pop_front();
        }
        self.wait = match self.failed_at.is_empty() {
            true => FIRST_WAIT,
            false => (self.wait * 2).min(LONGEST_WAIT),
        };
        self.failed_at.push_back(now);
        self.last = happened;
        self.disabled = self.failed_at.len() >= TIMES;
        self.due = (!self.disabled).then_some(now + self.wait);
        self.due.map(|_| self.wait)
    }

    /// How many times the instance failed within [`WINDOW`] of its last failure.
    pub(super) fn failures(&self) -> usize {
        self.failed_at.len()
    }

    /// Whether the instance waits to be made anew or was given up.
    pub(super) fn failed_now(&self) -> bool {
        self.due.is_some() || self.disabled
    }

    /// Whether there is nothing left to keep: the instance runs and did not fail within [`WINDOW`] before `now`.
    fn spent(&self, now: Duration) -> bool {
        !self.failed_now()
            && (self.failed_at.back()).is_none_or(|at| now.saturating_sub(*at) >= WINDOW)
    }
}

/// The devices of an output that were left playing what Jukelet played when an instance of it failed, and when it
/// last failed: the instance made anew stops them when it lists them, within [`WINDOW`] of that failure. A device it
/// finds later may play what someone else started by then, which is not Jukelet's to stop.
#[derive(Debug, Default)]
pub(super) struct LeftPlaying {
    devices: BTreeSet<String>,
    /// When the output last failed, in the node's time.
    at: Duration,
}

/// How a client names a plugin instance, as `failed` of `node.overview` does.
#[derive(Debug, PartialEq, Eq)]
struct Described {
    kind: InstanceKind,
    name: String,
    station: Option<ConfigKey>,
    plugin: String,
}

/// What follows a failure, for the log: when the instance is made anew, or that it is not.
fn what_follows(next: Option<Duration>) -> String {
    match next {
        Some(wait) => format!("It is made anew in {}", span(wait)),
        None => format!(
            "It failed {TIMES} times within {} minutes and is not made anew until the node starts again or the \
             configuration changes it",
            WINDOW.as_secs() / 60
        ),
    }
}

/// What the log says of a panic as the configuration let an instance go, after its name.
fn panicked_as_let_go(said: &str) -> String {
    format!("panicked as the configuration let it go: {said}")
}

/// A deadline in words: in milliseconds below a second, as a test's, and to the second above.
fn within(deadline: Duration) -> String {
    match deadline < Duration::from_secs(1) {
        true => format!("{} ms", deadline.as_millis()),
        false => span(deadline),
    }
}

/// A wait in words, to the second.
fn span(wait: Duration) -> String {
    let seconds = wait.as_secs();
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
}

impl Node {
    /// Says each instance that failed since this was last done, takes what it had for gone, and notes when it is
    /// made anew.
    pub(super) fn contain(&mut self) {
        let sources: Vec<(ConfigKey, Failure)> = (self.sources.iter_mut())
            .filter_map(|(key, source)| Some((key.clone(), source.plugin.inner.take_failure()?)))
            .collect();
        let outputs: Vec<(usize, Failure)> = (self.outputs.iter_mut())
            .filter_map(|(number, output)| Some((*number, output.plugin.take_failure()?)))
            .collect();
        let surfaces: Vec<(usize, Failure)> = (self.surfaces.iter_mut())
            .filter_map(|(number, surface)| Some((*number, surface.plugin.take_failure()?)))
            .collect();
        let integrations: Vec<(ConfigKey, Failure)> = (self.integrations.iter_mut())
            .filter_map(|(key, made)| Some((key.clone(), made.plugin.take_failure()?)))
            .collect();
        // An integration has nothing the node must take for gone: what it asked and was not performed is dropped
        // with it, unanswered, and the instance made anew is handed the state the node last reported, as a new one is.
        // What it said may hold a secret it was handed in its settings, which is said neither in the log nor in
        // `node.overview`.
        for (key, failure) in integrations {
            let failure = failure.scrubbed(|said| self.without_secrets(&key, said));
            let next = self.note_failure(Named::Integration(key.clone()), &failure);
            let plugin = &self.integrations[&key].instance.plugin;
            self.log.push(format!(
                "integration '{key}' (plugin '{plugin}') {}. {}, and it is told nothing meanwhile",
                failure.happened(),
                what_follows(next)
            ));
        }
        for (key, failure) in sources {
            let next = self.note_failure(Named::Source(key.clone()), &failure);
            self.source_failed(key, &failure, next);
        }
        for (number, failure) in outputs {
            let next = self.note_failure(Named::Output(number), &failure);
            self.output_failed(number, &failure, next);
        }
        for (number, failure) in surfaces {
            let next = self.note_failure(Named::Surface(number), &failure);
            self.surface_failed(number, &failure, next);
        }
        // An instance that failed on a thread of its own and was not let go well there is said after its failure, an
        // integration's without the secrets it was handed.
        let mut dropped: Vec<String> = (self.sources.values())
            .filter_map(|source| source.plugin.inner.dropped())
            .collect();
        dropped.extend((self.outputs.values()).filter_map(|output| output.plugin.dropped()));
        dropped.extend((self.surfaces.values()).filter_map(|surface| surface.plugin.dropped()));
        let integrations: Vec<(ConfigKey, String)> = (self.integrations.iter())
            .filter_map(|(key, made)| Some((key.clone(), made.plugin.dropped()?)))
            .collect();
        for (key, line) in integrations {
            dropped.push(self.without_secrets(&key, line));
        }
        for line in dropped {
            self.log.push(line);
        }
    }

    /// Notes a failure of `named`, and says how long until it is made anew: none if it failed too often.
    fn note_failure(&mut self, named: Named, failure: &Failure) -> Option<Duration> {
        let now = self.running;
        let restarts = self.restarts.entry(named).or_default();
        restarts.failed(now, shown(&failure.happened()))
    }

    /// The items the configuration places of a source that failed are unavailable, as items it does not have, and are
    /// not shown as the cache kept them: they are described at once, which a source that failed is not asked for.
    ///
    /// The entries of its lists that the node shows keep their tiles: they play from the forms their list gave, as
    /// they do while their source is out of reach, and one that needs its source to play is refused when pressed.
    fn source_failed(&mut self, key: ConfigKey, failure: &Failure, next: Option<Duration>) {
        let Some(source) = self.sources.get(&key) else {
            return;
        };
        self.log.push(format!(
            "source '{key}' (plugin '{}') {}. {}, and its items are unavailable meanwhile",
            source.instance.plugin,
            failure.happened(),
            what_follows(next)
        ));
        let items = self.placed_of(&key);
        self.describe_some(&items);
    }

    /// The items the configuration places of the source `key`.
    fn placed_of(&self, key: &ConfigKey) -> Vec<ItemId> {
        let config = &self.config;
        (self.placed.iter())
            .filter(|(_, at)| (config.items.get(**at)).is_some_and(|item| item.source == *key))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Notes, as a call of the output that plays on the device `device` answers, what the devices of its instance may
    /// play of Jukelet's if the instance failed in it, or before: the node handles the answer as a request that ended,
    /// or a stop that was not done, while the device plays on. `handed` says that the call handed the device a request,
    /// which it may have taken before the instance failed.
    pub(super) fn note_left_playing(&mut self, device: &ConfigKey, handed: bool) {
        let Some(output) =
            (self.outputs.values()).find(|output| output.devices.values().any(|key| key == device))
        else {
            return;
        };
        if !output.plugin.failed() {
            return;
        }
        let playing = &self.playing;
        let left: BTreeSet<String> = (output.devices.iter())
            .filter(|(_, key)| {
                (handed && *key == device) || matches!(playing.get(*key), Some(Some(_)))
            })
            .map(|(id, _)| id.clone())
            .collect();
        if !left.is_empty() {
            let noted = self.left_playing.entry(output.key.clone()).or_default();
            noted.devices.extend(left);
            noted.at = self.running;
        }
    }

    /// Forgets what devices were left playing by an output that failed [`WINDOW`] ago or longer.
    pub(super) fn forget_old_left_playing(&mut self) {
        let now = self.running;
        self.left_playing
            .retain(|_, noted| now.saturating_sub(noted.at) < WINDOW);
    }

    /// The devices of an output that failed detach: a press that would play on them is refused, as on a device that
    /// is gone, and the core ends what played there. What a device was playing of Jukelet's is noted: nothing is left
    /// to stop it now, and a stream goes on while the node takes the speaker for silent, so the instance made anew
    /// stops it as soon as it finds the device again. An output that is given up forgets it: whenever it comes back,
    /// what its devices play then is not known to be Jukelet's.
    fn output_failed(&mut self, number: usize, failure: &Failure, next: Option<Duration>) {
        let Some(output) = self.outputs.get_mut(&number) else {
            return;
        };
        let devices = std::mem::take(&mut output.devices);
        output.declared.clear();
        let playing = &self.playing;
        let mut left: BTreeSet<String> = (devices.iter())
            .filter(|(_, key)| matches!(playing.get(*key), Some(Some(_))))
            .map(|(device, _)| device.clone())
            .collect();
        // Those noted as the call that failed answered, before the node took their requests for ended, and those
        // that an instance of the output that failed before left playing, which none made anew has stopped yet.
        if let Some(noted) = self.left_playing.get(&output.key) {
            left.extend(noted.devices.iter().cloned());
        }
        let devices_now = match (next.is_some(), left.is_empty()) {
            (true, true) => "; until then its devices count as gone",
            (true, false) => {
                "; until then its devices count as gone, and what Jukelet played on them, which may play on, is \
                 stopped when the output made anew finds them"
            }
            (false, true) => ": its devices count as gone",
            (false, false) => {
                ": its devices count as gone, and what Jukelet played on them may play on, as nothing is left to \
                 stop it"
            }
        };
        self.log.push(format!(
            "output '{}' (plugin '{}') {}. {}{devices_now}",
            output.key,
            output.instance.plugin,
            failure.happened(),
            what_follows(next)
        ));
        if next.is_none() {
            self.left_playing.remove(&output.key);
        } else if !left.is_empty() {
            let noted = self.left_playing.entry(output.key.clone()).or_default();
            noted.devices.extend(left);
            noted.at = self.running;
        }
        for (_, device) in devices {
            self.step(Input::OutputDetached { output: device });
        }
    }

    /// The devices of a surface that failed detach, as devices that are unplugged; they may keep showing what they
    /// were sent last, as nothing is left to clear them.
    fn surface_failed(&mut self, number: usize, failure: &Failure, next: Option<Duration>) {
        let Some(surface) = self.surfaces.get_mut(&number) else {
            return;
        };
        let devices = std::mem::take(&mut surface.devices);
        let devices_now = match next {
            Some(_) => "; until then its devices count as gone",
            None => ": its devices count as gone",
        };
        self.log.push(format!(
            "surface '{}' of station '{}' (plugin '{}') {}. {}{devices_now}",
            surface.place,
            surface.station,
            surface.instance.plugin,
            failure.happened(),
            what_follows(next)
        ));
        for (_, (id, _)) in devices {
            self.forget(id);
            self.step(Input::SurfaceDetached { surface: id });
        }
        self.say_clashing_names();
    }

    /// Whether the source of an item the configuration places failed.
    pub(super) fn of_failed_source(&self, item: ItemId) -> bool {
        (self.placed.get(&item))
            .and_then(|at| self.config.items.get(*at))
            .and_then(|item| self.sources.get(&item.source))
            .is_some_and(|source| source.plugin.inner.failed())
    }

    /// Makes anew, with `plugins`, each plugin instance that failed and whose wait is over (F-PLG-4). The program that
    /// runs the node calls this as it lets time pass ([`Node::advance`]), with the plugins it made the node with: one
    /// that does not runs without an instance that failed until the node starts again or the configuration changes
    /// it.
    pub fn make_anew(&mut self, plugins: &dyn Plugins) {
        // The program may let time pass once more after the shutdown, to say what the node logged: an instance made
        // then would only be let go again.
        if self.shutting_down {
            return;
        }
        let now = self.running;
        self.restarts.retain(|_, restarts| !restarts.spent(now));
        self.forget_old_left_playing();
        let due: Vec<Named> = (self.restarts.iter())
            .filter(|(_, restarts)| restarts.due.is_some_and(|due| due <= now))
            .map(|(named, _)| named.clone())
            .collect();
        for named in due {
            if let Some(restarts) = self.restarts.get_mut(&named) {
                restarts.due = None;
            }
            match named {
                Named::Source(key) => self.make_source_anew(key, plugins),
                Named::Output(number) => self.make_output_anew(number, plugins),
                Named::Surface(number) => self.make_surface_anew(number, plugins),
                Named::Integration(key) => self.make_integration_anew(key, plugins),
            }
        }
    }

    /// Makes a source anew in place of one that failed, and asks it for its items again, which were unavailable.
    fn make_source_anew(&mut self, key: ConfigKey, plugins: &dyn Plugins) {
        let Some(before) = (self.sources.get(&key)).filter(|source| source.plugin.inner.failed())
        else {
            return;
        };
        let instance = before.instance.clone();
        let what = format!("source '{key}' (plugin '{}')", instance.plugin);
        let requests = crate::http::Requests::default();
        match made(Fuse::default(), what.clone(), |fuse| {
            plugins.fused_source(&key, &instance, &requests, fuse)
        }) {
            Ok(plugin) => {
                let failed = plugin.failed();
                let mut source =
                    SourceInstance::new(instance, plugin, requests, self.cache.clone());
                // The service's wait is of the service, which the plugin's failure does not change.
                source.plugin.wait = before.plugin.wait;
                self.sources.insert(key.clone(), source);
                if failed {
                    return;
                }
                self.log.push(format!("{what} was made anew"));
                self.forget_lists_of(&BTreeSet::from([key.clone()]));
                self.accounts.remove(&key);
                let items = self.placed_of(&key);
                self.describe_some(&items);
                self.read_accounts();
            }
            Err(reason) => self.not_made_anew(Named::Source(key), &what, reason),
        }
    }

    /// Makes an output anew in place of one that failed. Its devices attach as it finds them, and what they were left
    /// playing is stopped then ([`Node::refresh_output`]).
    fn make_output_anew(&mut self, number: usize, plugins: &dyn Plugins) {
        let Some(before) = (self.outputs.get(&number)).filter(|output| output.plugin.failed())
        else {
            return;
        };
        let (key, instance) = (before.key.clone(), before.instance.clone());
        let what = format!("output '{key}' (plugin '{}')", instance.plugin);
        let next = &mut self.next_instance;
        match new_output(plugins, &self.queue, next, &key, &instance) {
            Ok((made, output)) => {
                let failed = output.plugin.failed();
                self.outputs.remove(&number);
                self.outputs.insert(made, output);
                self.renumber(Named::Output(number), Named::Output(made));
                if !failed {
                    self.log.push(format!("{what} was made anew"));
                    self.refresh_output(made);
                }
            }
            Err(reason) => self.not_made_anew(Named::Output(number), &what, reason),
        }
    }

    /// Makes a surface anew in place of one that failed, in the same place; its devices attach as it finds them.
    fn make_surface_anew(&mut self, number: usize, plugins: &dyn Plugins) {
        let Some(before) = (self.surfaces.get(&number)).filter(|surface| surface.plugin.failed())
        else {
            return;
        };
        let (station, place) = (before.station.clone(), before.place.clone());
        let instance = before.instance.clone();
        let what = format!(
            "surface '{place}' of station '{station}' (plugin '{}')",
            instance.plugin
        );
        let next = &mut self.next_instance;
        match new_surface(plugins, &self.queue, next, &station, &instance, place) {
            Ok((made, surface)) => {
                let failed = surface.plugin.failed();
                self.surfaces.remove(&number);
                self.surfaces.insert(made, surface);
                self.renumber(Named::Surface(number), Named::Surface(made));
                if !failed {
                    self.log.push(format!("{what} was made anew"));
                    self.refresh_surface(made);
                }
            }
            Err(reason) => self.not_made_anew(Named::Surface(number), &what, reason),
        }
    }

    /// Makes an integration anew in place of one that failed. It is handed the state the node last reported first, as a
    /// new one is, and then what changes; it was told nothing while it was down.
    fn make_integration_anew(&mut self, key: ConfigKey, plugins: &dyn Plugins) {
        let Some(before) = (self.integrations.get(&key)).filter(|made| made.plugin.failed()) else {
            return;
        };
        let instance = before.instance.clone();
        let what = format!("integration '{key}' (plugin '{}')", instance.plugin);
        match self.new_integration(&key, &instance, plugins) {
            Ok(made) => {
                let failed = made.plugin.failed();
                self.integrations.insert(key, made);
                if !failed {
                    self.log.push(format!("{what} was made anew"));
                }
            }
            Err(unmade) => {
                let reason = self.without_secrets(&key, unmade.reason());
                self.not_made_anew(Named::Integration(key), &what, reason);
            }
        }
    }

    /// Says in the log, as the configuration lets an instance go, a failure of it that was not said yet, with what
    /// went wrong as it was let go on its thread then, and a panic as it is dropped.
    pub(super) fn let_go_of<P: ?Sized>(&mut self, what: &str, plugin: &mut Contained<P>) {
        if let Some(failure) = plugin.take_failure() {
            self.log.push(failure.let_go(what));
        }
        if let Some(line) = plugin.dropped() {
            self.log.push(line);
        }
        if let Some(happened) = plugin.release() {
            self.log.push(format!("{what} {happened}"));
        }
    }

    /// The instances that failed and do not run now, as `node.overview` describes them to `caller`. What happened to
    /// each is said to an integration as [`NOT_SHOWN`]: what a plugin said may hold anything it was handed or saw, as
    /// the key of a private profile in an event, and whoever reaches an integration's service reads what it is told.
    pub(super) fn failed_instances(&self, caller: &Caller) -> Vec<FailedInstance> {
        let told = caller.integration_key().is_none();
        let now = self.running;
        let mut failed: Vec<FailedInstance> = Vec::new();
        for (named, restarts) in &self.restarts {
            if !restarts.failed_now() {
                continue;
            }
            let Some(Described {
                kind,
                name,
                station,
                plugin,
            }) = self.described(named)
            else {
                continue;
            };
            // A wait that is over and not acted on yet is said as none left, not as a wait that went negative.
            let again_in_s = (restarts.due)
                .map(|due| u32::try_from(due.saturating_sub(now).as_secs()).unwrap_or(u32::MAX));
            failed.push(FailedInstance {
                kind,
                name,
                station,
                plugin,
                failure: match told {
                    true => restarts.last.clone(),
                    false => NOT_SHOWN.into(),
                },
                failures: u32::try_from(restarts.failures()).unwrap_or(u32::MAX),
                again_in_s,
            });
        }
        // Sources first, then outputs and surfaces, each in the order of its name: numbers say nothing to a client.
        failed.sort_by(|one, other| {
            (one.kind as u8, &one.station, &one.name).cmp(&(
                other.kind as u8,
                &other.station,
                &other.name,
            ))
        });
        failed
    }

    /// How a client names the instance `named`, as `failed` of `node.overview` does; none when the configuration no
    /// longer has it.
    fn described(&self, named: &Named) -> Option<Described> {
        let (kind, name, station, plugin) = match named {
            Named::Source(key) => {
                let source = self.sources.get(key)?;
                (
                    InstanceKind::Source,
                    key.to_string(),
                    None,
                    &source.instance.plugin,
                )
            }
            Named::Output(number) => {
                let output = self.outputs.get(number)?;
                (
                    InstanceKind::Output,
                    output.key.to_string(),
                    None,
                    &output.instance.plugin,
                )
            }
            Named::Surface(number) => {
                let surface = self.surfaces.get(number)?;
                (
                    InstanceKind::Surface,
                    surface.place.clone(),
                    Some(surface.station.clone()),
                    &surface.instance.plugin,
                )
            }
            Named::Integration(key) => {
                let made = self.integrations.get(key)?;
                (
                    InstanceKind::Integration,
                    key.to_string(),
                    None,
                    &made.instance.plugin,
                )
            }
        };
        Some(Described {
            kind,
            name,
            station,
            plugin: plugin.to_string(),
        })
    }

    /// `plugin.restart`: makes the instance that `restart` names anew at the node's next step ([`Node::make_anew`]),
    /// whether it waits for that or was given up, and forgets how often it failed, as a change of its settings does
    /// (F-PLG-4). What happened to it last is said until then. Refused for an instance that does not fail now. The
    /// audit trail records who asked for it first, and nothing is done when it cannot.
    pub fn restart_plugin(
        &mut self,
        caller: &Caller,
        restart: &RestartPlugin,
    ) -> Result<(), Error> {
        crate::permissions::check::<RestartPlugin>(caller, None)?;
        let asked = |described: &Described| {
            described.kind == restart.kind
                && described.name == restart.name
                && described.station == restart.station
        };
        let found = (self.restarts.iter())
            .filter(|(_, restarts)| restarts.failed_now())
            .map(|(named, _)| named)
            .find(|named| {
                self.described(named)
                    .is_some_and(|described| asked(&described))
            })
            .cloned();
        let what = match (restart.kind, &restart.station) {
            (InstanceKind::Source, _) => format!("source '{}'", restart.name),
            (InstanceKind::Output, _) => format!("output '{}'", restart.name),
            (InstanceKind::Integration, _) => format!("integration '{}'", restart.name),
            (InstanceKind::Surface, Some(station)) => {
                format!("surface '{}' of station '{station}'", restart.name)
            }
            (InstanceKind::Surface, None) => {
                format!("surface '{}' without a station", restart.name)
            }
        };
        let Some(named) = found else {
            return Err(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "the {what} does not fail now: it runs again, or the configuration has none so named"
                ),
                reason: Some("not-failed".into()),
            });
        };
        let asked = Audited::PluginRestarted {
            instance: restart.kind,
            name: restart.name.clone(),
            station: restart.station.clone(),
        };
        if self.audit(caller, asked).is_none() {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!(
                    "the {what} is not made anew: the audit trail could not record it; the node's log says why"
                ),
                reason: Some("not-audited".into()),
            });
        }
        let now = self.running;
        if let Some(restarts) = self.restarts.get_mut(&named) {
            *restarts = Restarts {
                due: Some(now),
                last: std::mem::take(&mut restarts.last),
                ..Restarts::default()
            };
        }
        self.log
            .push(format!("{what} is made anew, as asked through the API"));
        Ok(())
    }

    /// Keeps the failures of an instance under the number of the instance made in its place.
    fn renumber(&mut self, before: Named, now: Named) {
        if let Some(restarts) = self.restarts.remove(&before) {
            self.restarts.insert(now, restarts);
        }
    }

    /// Notes that the program could not make `named` anew, for `reason`, as a failure of it.
    fn not_made_anew(&mut self, named: Named, what: &str, reason: String) {
        let failure = Failure {
            call: REMAKING,
            how: How::Said(reason),
        };
        let next = self.note_failure(named.clone(), &failure);
        let mut line = format!("{what} {}. {}", failure.happened(), what_follows(next));
        // An output that is given up forgets what its devices were left playing, as one that fails in a call does.
        if let (None, Named::Output(number)) = (next, &named)
            && let Some(output) = self.outputs.get(number)
            && self.left_playing.remove(&output.key).is_some()
        {
            line.push_str(
                "; what Jukelet played on its devices may play on, as nothing is left to stop it",
            );
        }
        self.log.push(line);
    }

    /// Stops, with the output `index` made anew, what the devices it lists now were left playing when an instance of
    /// it failed: Jukelet started it, and the core took it for ended. Only within [`WINDOW`] of the output's last
    /// failure, whether the instance was made anew as time went by, by a change of the configuration or finds the
    /// device later.
    pub(super) fn stop_what_was_left_playing(&mut self, index: usize, listed: &[String]) {
        self.forget_old_left_playing();
        let Some(output) = self.outputs.get_mut(&index) else {
            return;
        };
        let Some(left) = self.left_playing.get_mut(&output.key) else {
            return;
        };
        for device in listed {
            if !left.devices.remove(device) {
                continue;
            }
            match output.plugin.stop(device.clone()) {
                Ok(()) => self.log.push(format!(
                    "output '{}': stopped what the device '{device}' was left playing when the output failed",
                    output.key
                )),
                Err(error) => self.log.push(format!(
                    "output '{}': what the device '{device}' was left playing when the output failed could not be \
                     stopped: {error:?}",
                    output.key
                )),
            }
        }
        if left.devices.is_empty() {
            self.left_playing.remove(&output.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::Watch;
    use jukelet_plugin_simulators::{Fault, Faults, Faulty};

    struct Panicking;

    impl Surface for Panicking {
        fn devices(&mut self) -> Result<Vec<SurfaceDevice>, PluginError> {
            panic!("no devices for {}", "you")
        }
        fn set_key_image(&mut self, _: String, _: u8, _: u8, _: Image) -> Result<(), PluginError> {
            std::panic::panic_any(7_u8)
        }
        fn clear(&mut self, _: String) -> Result<(), PluginError> {
            panic!("dark")
        }
        fn set_brightness(&mut self, _: String, _: u8) -> Result<(), PluginError> {
            Ok(())
        }
    }

    /// Panics as it is dropped.
    struct Fragile;

    impl Drop for Fragile {
        fn drop(&mut self) {
            panic!("broken while dropped");
        }
    }

    impl Surface for Fragile {
        fn devices(&mut self) -> Result<Vec<SurfaceDevice>, PluginError> {
            Ok(Vec::new())
        }
        fn set_key_image(&mut self, _: String, _: u8, _: u8, _: Image) -> Result<(), PluginError> {
            panic!("no image")
        }
        fn clear(&mut self, _: String) -> Result<(), PluginError> {
            Ok(())
        }
        fn set_brightness(&mut self, _: String, _: u8) -> Result<(), PluginError> {
            Ok(())
        }
    }

    fn image() -> Image {
        Image {
            width: 1,
            height: 1,
            rgb: vec![0; 3],
        }
    }

    /// What the panic said that failed the instance.
    fn said_in(failure: &Failure) -> &str {
        match &failure.how {
            How::Said(said) => said,
            How::Unanswered(_) | How::Lost => "",
        }
    }

    fn contained(surface: impl Surface + 'static) -> Contained<dyn Surface> {
        Contained::new(Box::new(surface), Fuse::default())
    }

    #[test]
    fn a_panic_is_answered_as_a_failure_and_the_instance_is_asked_nothing_more() {
        let mut surface = contained(Panicking);
        assert_eq!(surface.set_brightness("deck".into(), 50), Ok(()));
        assert_eq!(surface.clear("deck".into()), Err(failed()));
        assert!(surface.failed());
        let failure = surface.take_failure().expect("the failure is kept");
        assert_eq!((failure.call, said_in(&failure)), ("surface.clear", "dark"));
        assert!(surface.take_failure().is_none(), "it is taken once");
        // Not asked: it would answer `Ok` if it were.
        assert_eq!(surface.set_brightness("deck".into(), 50), Err(failed()));
        assert!(surface.take_failure().is_none());
    }

    #[test]
    fn what_a_panic_said_is_its_message_if_it_has_one() {
        let mut formatted = contained(Panicking);
        assert_eq!(formatted.devices(), Err(failed()));
        let failure = formatted.take_failure().expect("the failure is kept");
        assert_eq!(said_in(&failure), "no devices for you");
        let mut other = contained(Panicking);
        assert_eq!(
            other.set_key_image("deck".into(), 0, 0, image()),
            Err(failed())
        );
        let failure = other.take_failure().expect("the failure is kept");
        assert_eq!(said_in(&failure), "it said nothing in words");
    }

    #[test]
    fn a_panic_in_dropping_an_instance_is_let_go() {
        let mut surface = contained(Fragile);
        assert_eq!(
            surface.set_key_image("deck".into(), 0, 0, image()),
            Err(failed())
        );
        assert!(surface.failed());
        drop(contained(Fragile));
    }

    /// Says whether it is dropped.
    struct Watched(Rc<RefCell<bool>>);

    impl Drop for Watched {
        fn drop(&mut self) {
            *self.0.borrow_mut() = true;
        }
    }

    impl Surface for Watched {
        fn devices(&mut self) -> Result<Vec<SurfaceDevice>, PluginError> {
            Ok(Vec::new())
        }
        fn set_key_image(&mut self, _: String, _: u8, _: u8, _: Image) -> Result<(), PluginError> {
            Ok(())
        }
        fn clear(&mut self, _: String) -> Result<(), PluginError> {
            Ok(())
        }
        fn set_brightness(&mut self, _: String, _: u8) -> Result<(), PluginError> {
            Ok(())
        }
    }

    #[test]
    fn a_panic_in_a_call_of_the_program_fails_the_instance_for_the_node_too() {
        let dropped = Rc::new(RefCell::new(false));
        let fuse = Fuse::default();
        let mut surface = Contained::new(
            Box::new(Watched(dropped.clone())) as Box<dyn Surface>,
            fuse.clone(),
        );
        assert_eq!(fuse.call("poll", || 3), Some(3));
        assert_eq!(fuse.call("poll", || -> u8 { panic!("unreadable") }), None);
        assert!(fuse.blown() && surface.failed());
        assert_eq!(
            fuse.call("poll", || 3),
            None,
            "the program does not call it again"
        );
        // The node does not either: it would answer `Ok` if it were asked.
        assert_eq!(surface.clear("deck".into()), Err(failed()));
        assert!(*dropped.borrow(), "the node lets it go");
        let failure = surface.take_failure().expect("the failure is kept");
        assert_eq!((failure.call, said_in(&failure)), ("poll", "unreadable"));
        assert!(surface.take_failure().is_none(), "it is taken once");
    }

    #[test]
    fn a_panic_in_a_call_of_the_node_fails_the_instance_for_the_program_too() {
        let fuse = Fuse::default();
        let mut surface = Contained::new(Box::new(Panicking) as Box<dyn Surface>, fuse.clone());
        assert_eq!(surface.clear("deck".into()), Err(failed()));
        assert!(fuse.blown());
        assert_eq!(fuse.call("poll", || 3), None);
    }

    #[test]
    fn a_panic_while_an_instance_is_made_makes_one_that_failed() {
        let fuse = Fuse::default();
        let named = "surface 'deck'".to_owned();
        let panicked = made::<dyn Surface>(fuse.clone(), named.clone(), |_| panic!("no such deck"));
        let Ok(mut surface) = panicked else {
            panic!("an instance that failed is made");
        };
        assert!(surface.failed() && fuse.blown());
        assert_eq!(surface.clear("deck".into()), Err(failed()));
        let failure = surface.take_failure().expect("the failure is kept");
        assert_eq!(
            failure.happened(),
            "panicked while it was made: no such deck"
        );
        // A reason that the program gives why there is none is answered.
        let refused = made::<dyn Surface>(Fuse::default(), named, |_| Err("not here".into()));
        assert_eq!(refused.err().as_deref(), Some("not here"));
    }

    #[test]
    fn a_panic_as_an_instance_is_let_go_is_said() {
        let mut fragile = contained(Fragile);
        assert_eq!(
            fragile.release().as_deref(),
            Some("panicked as the configuration let it go: broken while dropped")
        );
        assert_eq!(fragile.release(), None, "it is let go once");
        let dropped = Rc::new(RefCell::new(false));
        let mut watched = contained(Watched(dropped.clone()));
        assert_eq!(watched.release(), None);
        assert!(*dropped.borrow());
    }

    /// The deadline of the tests of instances on threads of their own.
    const QUICK: Duration = Duration::from_millis(200);

    /// A surface on a thread of its own behind the boundary, whose calls and drop fail as `faults` are armed.
    fn apart(faults: &Faults) -> Contained<dyn Surface> {
        let fuse = Fuse::default();
        fuse.name("surface 'deck'".into());
        let faults = faults.clone();
        let make = move || {
            let watched = Watched(Rc::default());
            Ok(
                Box::new(Faulty::new(Box::new(watched) as Box<dyn Surface>, faults))
                    as Box<dyn Surface>,
            )
        };
        let apart = super::super::Apart::make_within(&fuse, QUICK, make).expect("it is made");
        Contained::new(Box::new(apart), fuse)
    }

    /// An instance on a thread of its own that does not answer a call in time fails as one that panicked: the call is
    /// answered that it failed, the node takes the failure once and asks it nothing more.
    #[test]
    fn a_call_not_answered_in_time_fails_the_instance_as_a_panic_does() {
        let faults = Faults::new();
        let mut surface = apart(&faults);
        faults.arm("surface.clear", Fault::Stall(QUICK * 2));
        assert_eq!(surface.clear("deck".into()), Err(failed()));
        assert!(surface.failed());
        let failure = surface.take_failure().expect("the failure is kept");
        assert_eq!(
            failure.happened(),
            "did not answer within 200 ms in surface.clear"
        );
        assert!(surface.take_failure().is_none(), "it is taken once");
        assert_eq!(surface.set_brightness("deck".into(), 50), Err(failed()));
        assert_eq!(faults.calls(), ["surface.clear"]);
    }

    /// What goes wrong as the configuration lets go of an instance on a thread of its own is said, as a panic in the
    /// drop of one on the node's thread is.
    #[test]
    fn a_failure_as_an_instance_on_its_thread_is_let_go_is_said() {
        let faults = Faults::new();
        let mut panicking = apart(&faults);
        faults.arm("drop", Fault::Panic);
        assert_eq!(
            panicking.release().as_deref(),
            Some("panicked as the configuration let it go: made to panic in drop")
        );
        let faults = Faults::new();
        let mut slow = apart(&faults);
        faults.arm("drop", Fault::Stall(QUICK * 3));
        let began = std::time::Instant::now();
        assert_eq!(
            slow.release().as_deref(),
            Some(
                "did not let go within 200 ms as the configuration let it go, and is left to end by itself"
            )
        );
        assert!(
            began.elapsed() < QUICK * 3,
            "its thread is not waited for longer"
        );
        let faults = Faults::new();
        assert_eq!(apart(&faults).release(), None);
        assert!(faults.dropped());
    }

    /// What goes wrong as an instance on a thread of its own is let go after it failed is kept, once, for the node to
    /// say after the failure.
    #[test]
    fn a_failure_as_an_instance_on_its_thread_is_let_go_after_it_failed_is_kept() {
        let faults = Faults::new();
        let mut panicking = apart(&faults);
        faults.arm("surface.clear", Fault::Panic);
        faults.arm("drop", Fault::Panic);
        assert_eq!(panicking.clear("deck".into()), Err(failed()));
        assert_eq!(panicking.dropped(), None, "not before its failure is taken");
        assert!(panicking.take_failure().is_some());
        assert_eq!(
            panicking.dropped().as_deref(),
            Some("surface 'deck' panicked as it was let go after it failed: made to panic in drop")
        );
        assert_eq!(panicking.dropped(), None, "it is said once");
        let faults = Faults::new();
        let mut slow = apart(&faults);
        faults.arm("surface.clear", Fault::Panic);
        faults.arm("drop", Fault::Stall(QUICK * 3));
        assert_eq!(slow.clear("deck".into()), Err(failed()));
        assert!(slow.take_failure().is_some());
        assert_eq!(
            slow.dropped().as_deref(),
            Some(
                "surface 'deck' did not let go within 200 ms after it failed, and is left to end by itself"
            )
        );
        let faults = Faults::new();
        let mut abandoned = apart(&faults);
        faults.arm("surface.clear", Fault::Stall(QUICK * 2));
        assert_eq!(abandoned.clear("deck".into()), Err(failed()));
        assert!(abandoned.take_failure().is_some());
        assert_eq!(
            abandoned.dropped(),
            None,
            "an abandoned instance is not waited for"
        );
    }

    #[test]
    fn a_panic_in_what_the_program_keeps_of_sign_ins_is_an_error() {
        assert_eq!(guarded("kept-sign-ins.kept", || Ok::<_, String>(3)), Ok(3));
        assert_eq!(
            guarded("kept-sign-ins.kept", || -> Result<u8, String> {
                panic!("no {}", "store")
            }),
            Err("it panicked: no store".into())
        );
    }

    /// The calls under way that a test saw, by the instance's name and the call.
    type Seen = Rc<RefCell<Vec<Option<(String, &'static str)>>>>;

    /// An instance that notes, as it is dropped, which call the node's thread is in.
    struct Noting(Watch, Seen);

    impl Drop for Noting {
        fn drop(&mut self) {
            self.1.borrow_mut().push(under_way(&self.0));
        }
    }

    fn under_way(watch: &Watch) -> Option<(String, &'static str)> {
        (watch.under_way()).map(|under_way| (under_way.what.to_string(), under_way.call))
    }

    /// A plugin that is slow to let go of what it holds, as one that waits for its device as it is dropped, holds the
    /// node there: its drop is noted as its call, as the configuration lets it go and as the node drops it, and so are
    /// the calls of what the program keeps of sign-ins.
    #[test]
    fn a_drop_and_what_is_kept_of_sign_ins_are_noted_as_calls() {
        let watch = Watch::default();
        let seen = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    watch.watch_this_thread();
                    let seen = Rc::new(RefCell::new(Vec::new()));
                    let named = |what: &str| {
                        let fuse = Fuse::default();
                        fuse.name(what.into());
                        fuse
                    };
                    let noting = || Box::new(Noting(watch.clone(), seen.clone()));
                    let mut released = Contained::new(noting(), named("output 'speakers'"));
                    assert_eq!(released.release(), None);
                    drop(Contained::new(noting(), named("surface 'deck'")));
                    let kept = guarded("kept-sign-ins.kept", || {
                        seen.borrow_mut().push(under_way(&watch));
                        Ok::<_, String>(())
                    });
                    assert_eq!(kept, Ok(()));
                    assert_eq!(under_way(&watch), None);
                    seen.take()
                })
                .join()
                .unwrap()
        });
        let noted = |what: &str, call| Some((what.to_owned(), call));
        assert_eq!(
            seen,
            [
                noted("output 'speakers'", DROP),
                noted("surface 'deck'", DROP),
                noted(SIGN_INS, "kept-sign-ins.kept"),
            ]
        );
    }

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// The waits of an instance that fails at each of `at`, in seconds of the node's time: none once it is given up.
    fn waits(at: &[u64]) -> Vec<Option<u64>> {
        let mut restarts = Restarts::default();
        (at.iter())
            .map(|at| {
                restarts
                    .failed(seconds(*at), String::new())
                    .map(|wait| wait.as_secs())
            })
            .collect()
    }

    #[test]
    fn the_wait_doubles_with_each_failure_within_ten_minutes_and_five_give_it_up() {
        assert_eq!(
            waits(&[0, 1, 3, 7, 15]),
            [Some(1), Some(2), Some(4), Some(8), None]
        );
        // Ten minutes after its last failure, it starts from a second again.
        assert_eq!(
            waits(&[0, 1, 3, 603, 604]),
            [Some(1), Some(2), Some(4), Some(1), Some(2)]
        );
    }

    #[test]
    fn the_wait_grows_to_five_minutes_while_failures_are_too_far_apart_to_give_it_up() {
        // A failure every three minutes: four of them within ten minutes, never five.
        let at: Vec<u64> = (0..12).map(|n| n * 180).collect();
        assert_eq!(
            waits(&at),
            [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300].map(Some)
        );
    }

    #[test]
    fn a_wait_is_said_to_the_second() {
        assert_eq!(span(seconds(1)), "1 s");
        assert_eq!(span(seconds(64)), "1 min 4 s");
        assert_eq!(span(seconds(300)), "5 min");
    }
}
