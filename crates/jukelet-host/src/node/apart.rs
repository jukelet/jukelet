//! Plugin instances that live on threads of their own, each call with a deadline (F-PLG-4, ADR 0004, ADR 0042).
//!
//! A program makes a linked instance with [`Apart::make`] and hands the node the [`Apart`] in its place. The instance
//! is made on a thread of its own and lives there until it is let go. The node hands it each call there and waits for
//! the answer until the call's deadline, [`DEADLINE`]; so do the calls the program makes of the instance itself, as it
//! polls the instance's devices, through the [`Hand`] it keeps on it. A call that is not answered within the deadline
//! fails as a panic does: the instance is abandoned, the node says so once ("did not answer within 5 s in
//! output.play"), takes what the instance had for gone, makes it anew after a wait and gives it up when it keeps
//! failing, as for a panic (the module `contain`). A panic on the instance's thread is caught there and is said as it
//! is said of an instance on the node's thread.
//!
//! Rust cannot stop a thread from outside. An abandoned instance's thread is left to end by itself: once the call
//! returns, what it answered is dropped, and the thread drops the instance and ends. Until then the instance may still
//! hold what it opened, as a device that only one instance can open, so the instance made anew may not open it, and
//! what the call does still happens, as a play that starts a speaker. A call that never returns keeps its thread until
//! the program ends. The waits before an instance is made anew bound how often that happens, not how many threads add
//! up: five failures within ten minutes give the instance up, but one that fails further apart waits at most five
//! minutes each time and is made anew, so an instance whose calls hang that way leaves a thread every five minutes or
//! so for as long as the program runs.
//!
//! The instance need not be `Send`, as it never leaves its thread; what makes it must be, and so must the arguments and
//! the answers of its calls. The host's sides that an instance is handed, the sink of its reports
//! ([`HostEvents`](jukelet_plugin_api::host_events::HostEvents)) and an integration's
//! [`HostApi`](jukelet_plugin_api::host_api::HostApi), are `Send` for that.
//!
//! A host without threads, as the node in a web browser, makes its instances in place, as the tests of the node do:
//! the node then calls them on its own thread, and a call that hangs holds it until it returns, which the watchdog
//! names ([`crate::watch`]).

use super::contain::{Failure, Fuse, failed, quietly, said};
use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_api::output::{Clip, Device as OutputDevice, Output, Overlay, PlayRequest};
use jukelet_plugin_api::source::{AccountState, AuthBegun, AuthError, SignedIn, Source};
use jukelet_plugin_api::surface::{Device as SurfaceDevice, Image, Surface};
use jukelet_plugin_api::tree_provider::{Node as PluginNode, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    AccountId, Error as PluginError, ExternalId, Item as PluginItem, ItemKind, ItemPage, Page,
    Picture, PlayableForm,
};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::Duration;

/// How long the node waits for the answer of a call of an instance that lives on a thread of its own, and for the
/// instance to be made and to be let go. It is as long as a request of the API waits for the node, so a request that
/// comes while a call hangs may still be told which call holds the node, and the next one is answered. Every call has
/// it for now; a call that never takes long normally can be given less once the watchdog's lines show how long the
/// longest normal call takes.
pub const DEADLINE: Duration = Duration::from_secs(5);

/// A call of the instance, run on its thread. It says whether the instance may be called again: not after a panic.
type Job<T> = Box<dyn FnOnce(&mut T) -> bool + Send>;

/// What became of making an instance on its thread.
enum Made {
    Ready,
    /// The reason the program gave why there is none.
    Refused(String),
    /// What the panic said.
    Panicked(String),
}

/// A plugin instance on a thread of its own: the node's hand on it, which the program hands the node in the place of
/// the instance. It answers the calls of the contract of what it holds, each on the instance's thread within
/// [`DEADLINE`]. Dropping it lets the instance go: its thread drops it and ends, and the node waits for that within
/// the deadline, so that what the instance held, as a device, is free for the next.
pub struct Apart<T: ?Sized + 'static>(Rc<Lane<T>>);

/// The program's hand on an instance on a thread of its own ([`Apart::hand`]). It does not keep the instance: once the
/// node lets it go, the hand reaches nothing.
pub struct Hand<T: ?Sized + 'static>(Weak<Lane<T>>);

impl<T: ?Sized> Clone for Hand<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// The node's side of an instance's thread.
struct Lane<T: ?Sized> {
    /// Where its calls go; none once the instance was abandoned, as its thread is no longer waited for.
    jobs: RefCell<Option<Sender<Job<T>>>>,
    /// What the instance's drop said on its thread, if it panicked; nothing if it did not.
    gone: Receiver<Option<String>>,
    /// Whether the instance failed, shared with the node and the program.
    fuse: Fuse,
    deadline: Duration,
}

impl<T: ?Sized + 'static> Apart<T> {
    /// Makes an instance with `make` on a thread of its own, within [`DEADLINE`]. `fuse` is the one the node handed the
    /// program for the instance ([`Plugins`](super::Plugins)). A reason `make` gives why there is none is answered, as a
    /// mistake of the configuration. A panic in it, or a `make` that does not return within the deadline, makes an
    /// instance that failed, as a panic in making one on the node's thread does: the node says so and makes it anew
    /// after a wait.
    pub fn make(
        fuse: &Fuse,
        make: impl FnOnce() -> Result<Box<T>, String> + Send + 'static,
    ) -> Result<Self, String> {
        Self::make_within(fuse, DEADLINE, make)
    }

    /// Makes an instance as [`make`](Self::make) does, with `deadline` in place of [`DEADLINE`] for each call, for
    /// tests that should not wait seconds for a plugin that does not answer.
    pub fn make_within(
        fuse: &Fuse,
        deadline: Duration,
        make: impl FnOnce() -> Result<Box<T>, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (jobs, waiting) = mpsc::channel::<Job<T>>();
        let (made, ready) = mpsc::sync_channel(1);
        let (left, gone) = mpsc::sync_channel(1);
        let apart = Self(Rc::new(Lane {
            jobs: RefCell::new(Some(jobs)),
            gone,
            fuse: fuse.clone(),
            deadline,
        }));
        // The name shows in what the system says of the thread, and in the line a panic on it prints.
        let name: String = (fuse.what().chars()).filter(|c| *c != '\0').collect();
        let thread = std::thread::Builder::new().name(name);
        if let Err(error) = thread.spawn(move || live(make, made, waiting, left)) {
            apart.0.abandon();
            fuse.fail(Failure::without_thread(error.to_string()));
            return Ok(apart);
        }
        match ready.recv_timeout(deadline) {
            Ok(Made::Ready) => Ok(apart),
            Ok(Made::Refused(reason)) => Err(reason),
            Ok(Made::Panicked(said)) => {
                fuse.fail(Failure::panicked_while_made(said));
                Ok(apart)
            }
            Err(RecvTimeoutError::Timeout) => {
                apart.0.abandon();
                fuse.fail(Failure::unanswered_while_made(deadline));
                Ok(apart)
            }
            Err(RecvTimeoutError::Disconnected) => {
                fuse.fail(Failure::lost_while_made());
                Ok(apart)
            }
        }
    }

    /// The program's hand on the instance, for the calls it makes of it itself.
    pub fn hand(&self) -> Hand<T> {
        Hand(Rc::downgrade(&self.0))
    }

    /// Makes `call` of the instance on its thread, as the program names it in the log, and answers what it returned:
    /// none if the instance failed before, panics in it or does not answer within the deadline. The node then drops
    /// the instance at its next step and says why, as for a call of its own.
    pub fn call<R: Send + 'static>(
        &self,
        call: &'static str,
        job: impl FnOnce(&mut T) -> R + Send + 'static,
    ) -> Option<R> {
        self.0.call(call, job)
    }

    /// A call of the contract, which the node notes itself as it makes it: one of an instance that failed answers that
    /// it failed.
    fn ask<R: Send + 'static>(
        &self,
        call: &'static str,
        job: impl FnOnce(&mut T) -> Result<R, PluginError> + Send + 'static,
    ) -> Result<R, PluginError> {
        self.0.ask(call, job).unwrap_or_else(|| Err(failed()))
    }
}

impl<T: ?Sized + 'static> Hand<T> {
    /// Makes `call` of the instance as [`Apart::call`] does; none also once the node let the instance go.
    pub fn call<R: Send + 'static>(
        &self,
        call: &'static str,
        job: impl FnOnce(&mut T) -> R + Send + 'static,
    ) -> Option<R> {
        self.0.upgrade()?.call(call, job)
    }

    /// Whether the node still has the instance.
    pub fn is_held(&self) -> bool {
        self.0.strong_count() > 0
    }
}

impl<T: ?Sized + 'static> Lane<T> {
    /// A call of the program's own, noted for the watchdog as the node notes its calls.
    fn call<R: Send + 'static>(
        &self,
        call: &'static str,
        job: impl FnOnce(&mut T) -> R + Send + 'static,
    ) -> Option<R> {
        crate::watch::during(&self.fuse.what(), call, || self.ask(call, job))
    }

    /// Hands the instance's thread `job`, the call `call`, and waits for its answer within the deadline. None if the
    /// instance failed before, panicked in it or did not answer in time: the fuse then says why, once.
    fn ask<R: Send + 'static>(
        &self,
        call: &'static str,
        job: impl FnOnce(&mut T) -> R + Send + 'static,
    ) -> Option<R> {
        if self.fuse.blown() {
            return None;
        }
        // A buffer of one, so that a late answer is left in a channel nobody reads, and the thread goes on.
        let (answer, answered) = mpsc::sync_channel(1);
        let job: Job<T> = Box::new(move |instance| {
            // The instance is never called again after a panic, so nothing of it is seen half changed (the module
            // `contain`): the thread lets it go at once.
            match catch_unwind(AssertUnwindSafe(|| job(instance))) {
                Ok(returned) => {
                    let _ = answer.send(Ok(returned));
                    true
                }
                Err(payload) => {
                    let _ = answer.send(Err(said(&*payload)));
                    quietly(move || drop(payload));
                    false
                }
            }
        });
        let sent = (self.jobs.borrow().as_ref()).is_some_and(|jobs| jobs.send(job).is_ok());
        if !sent {
            self.fuse.fail(Failure::lost(call));
            return None;
        }
        match answered.recv_timeout(self.deadline) {
            Ok(Ok(returned)) => Some(returned),
            Ok(Err(said)) => {
                self.fuse.fail(Failure::panicked(call, said));
                None
            }
            Err(RecvTimeoutError::Timeout) => {
                self.abandon();
                self.fuse.fail(Failure::unanswered(call, self.deadline));
                None
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.fuse.fail(Failure::lost(call));
                None
            }
        }
    }

    /// Stops waiting for the instance's thread: it gets no more calls, and drops the instance once the call it is in
    /// returns, if it ever does.
    fn abandon(&self) {
        self.jobs.borrow_mut().take();
    }
}

/// Lets the instance go: its thread drops it and ends. The node waits for that within the deadline, so that what the
/// instance held is free for an instance made in its place, and the fuse says what became of it if it panicked there
/// or took longer. An abandoned instance is not waited for.
impl<T: ?Sized> Drop for Lane<T> {
    fn drop(&mut self) {
        let Some(jobs) = self.jobs.get_mut().take() else {
            return;
        };
        drop(jobs);
        match self.gone.recv_timeout(self.deadline) {
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {}
            Ok(Some(said)) => self.fuse.dropped_panicked(said),
            Err(RecvTimeoutError::Timeout) => self.fuse.dropped_unanswered(self.deadline),
        }
    }
}

/// The life of an instance on its thread: made with `make`, said whether it was by `made`, called with each job of
/// `jobs` until they end or one panics, then dropped, which `left` says if it panicked.
fn live<T: ?Sized>(
    make: impl FnOnce() -> Result<Box<T>, String>,
    made: SyncSender<Made>,
    jobs: Receiver<Job<T>>,
    left: SyncSender<Option<String>>,
) {
    let mut instance = match catch_unwind(AssertUnwindSafe(make)) {
        Ok(Ok(instance)) => instance,
        Ok(Err(reason)) => {
            let _ = made.send(Made::Refused(reason));
            return;
        }
        Err(payload) => {
            let _ = made.send(Made::Panicked(said(&*payload)));
            quietly(move || drop(payload));
            return;
        }
    };
    // Nobody waits any more if making it took too long: the jobs then end at once.
    let _ = made.send(Made::Ready);
    drop(made);
    while let Ok(job) = jobs.recv() {
        if !job(&mut *instance) {
            break;
        }
    }
    let dropping = catch_unwind(AssertUnwindSafe(move || drop(instance)));
    let said = dropping.err().map(|payload| {
        let said = said(&*payload);
        quietly(move || drop(payload));
        said
    });
    let _ = left.send(said);
}

impl<T: Output + ?Sized + 'static> Output for Apart<T> {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, PluginError> {
        self.ask("output.devices", |output| output.devices())
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), PluginError> {
        self.ask("output.play", move |output| output.play(device, request))
    }

    fn stop(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.stop", move |output| output.stop(device))
    }

    fn pause(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.pause", move |output| output.pause(device))
    }

    fn resume(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.resume", move |output| output.resume(device))
    }

    fn announce(
        &mut self,
        device: String,
        clip: Clip,
        strategy: Overlay,
    ) -> Result<(), PluginError> {
        self.ask("output.announce", move |output| {
            output.announce(device, clip, strategy)
        })
    }

    fn volume(&mut self, device: String) -> Result<u8, PluginError> {
        self.ask("output.volume", move |output| output.volume(device))
    }

    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), PluginError> {
        self.ask("output.set-volume", move |output| {
            output.set_volume(device, percent)
        })
    }

    fn join(&mut self, device: String, coordinator: String) -> Result<(), PluginError> {
        self.ask("output.join", move |output| {
            output.join(device, coordinator)
        })
    }

    fn leave(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("output.leave", move |output| output.leave(device))
    }
}

impl<T: Surface + ?Sized + 'static> Surface for Apart<T> {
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
        self.ask("surface.set-key-image", move |surface| {
            surface.set_key_image(device, row, column, image)
        })
    }

    fn clear(&mut self, device: String) -> Result<(), PluginError> {
        self.ask("surface.clear", move |surface| surface.clear(device))
    }

    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), PluginError> {
        self.ask("surface.set-brightness", move |surface| {
            surface.set_brightness(device, percent)
        })
    }
}

impl<T: Integration + ?Sized + 'static> Integration for Apart<T> {
    fn changed(&mut self, event: String) {
        self.0.ask("integration.changed", move |integration| {
            integration.changed(event)
        });
    }

    fn answered(&mut self, request: u64, answer: Result<String, String>) {
        self.0.ask("integration.answered", move |integration| {
            integration.answered(request, answer)
        });
    }

    fn poll(&mut self) {
        self.0
            .ask("integration.poll", |integration| integration.poll());
    }
}

impl<T: Source + ?Sized + 'static> Source for Apart<T> {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<PluginItem>, PluginError> {
        self.ask("source.roots", move |source| source.roots(account))
    }

    fn get(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<PluginItem, PluginError> {
        self.ask("source.get", move |source| source.get(id, account))
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, PluginError> {
        self.ask("source.children", move |source| {
            source.children(id, page, account)
        })
    }

    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Vec<PlayableForm>, PluginError> {
        self.ask("source.forms", move |source| source.forms(id, account))
    }

    fn artwork(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Picture, PluginError> {
        self.ask("source.artwork", move |source| source.artwork(id, account))
    }

    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, PluginError> {
        self.ask("source.search", move |source| {
            source.search(query, kinds, page, account)
        })
    }

    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<AccountId>,
    ) -> Result<(), PluginError> {
        self.ask("source.set-favourite", move |source| {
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
        self.ask("source.begin-auth", move |source| {
            source.begin_auth(account, state)
        })
    }

    fn continue_auth(&mut self, account: AccountId, input: String) -> Result<SignedIn, AuthError> {
        (self.0.ask("source.continue-auth", move |source| {
            source.continue_auth(account, input)
        }))
        .unwrap_or_else(|| Err(AuthError::Failed(failed())))
    }

    fn end_auth(&mut self, account: AccountId) -> Result<(), PluginError> {
        self.ask("source.end-auth", move |source| source.end_auth(account))
    }

    /// The source's tree, which lives on the source's thread too. One that failed keeps its tree, so that what is asked
    /// of the tree is answered that the source failed, not that it has no tree.
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        match self.0.ask("source.tree", |source| source.tree().is_some()) {
            Some(false) => None,
            Some(true) | None => Some(self),
        }
    }
}

impl<T: Source + ?Sized + 'static> TreeProvider for Apart<T> {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<PluginNode>, PluginError> {
        self.ask("tree-provider.roots", move |source| {
            (source.tree()).map_or(Err(PluginError::NotSupported), |tree| tree.roots(account))
        })
    }

    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<NodePage, PluginError> {
        self.ask("tree-provider.child-nodes", move |source| {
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
        self.ask("tree-provider.entries", move |source| {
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
        self.ask("tree-provider.entries-by-prefix", move |source| {
            (source.tree()).map_or(Err(PluginError::NotSupported), |tree| {
                tree.entries_by_prefix(key, prefix, page, account)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_plugin_simulators::{Fault, Faults, Faulty};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    /// A surface with no devices that answers every call at once.
    struct Plain;

    impl Surface for Plain {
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

    /// The deadline of these tests.
    const QUICK: Duration = Duration::from_millis(200);

    fn named(what: &str) -> Fuse {
        let fuse = Fuse::default();
        fuse.name(what.into());
        fuse
    }

    /// What makes a plain surface whose calls fail as `faults` are armed.
    fn faulty(faults: &Faults) -> impl FnOnce() -> Result<Box<dyn Surface>, String> + Send + use<> {
        let faults = faults.clone();
        move || {
            Ok(Box::new(Faulty::new(
                Box::new(Plain) as Box<dyn Surface>,
                faults,
            )))
        }
    }

    /// What happened to the instance of `fuse`, as the log says it.
    fn happened(fuse: &Fuse) -> String {
        (fuse.take()).map_or_else(String::new, |failure| failure.happened())
    }

    /// Waits until `done`, for at most a few deadlines.
    fn until(done: impl Fn() -> bool) -> bool {
        let began = Instant::now();
        while !done() && began.elapsed() < QUICK * 20 {
            std::thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    #[test]
    fn an_instance_is_made_and_called_on_a_thread_of_its_own() {
        let fuse = named("surface 'deck'");
        let made_on = Arc::new(Mutex::new(None));
        let noted = made_on.clone();
        let mut apart = Apart::make(&fuse, move || {
            *noted.lock().unwrap() = Some(std::thread::current().id());
            Ok(Box::new(Plain))
        })
        .expect("it is made");
        let (called_on, name) = (apart.call("which", |_| {
            let thread = std::thread::current();
            (thread.id(), thread.name().map(str::to_owned))
        }))
        .expect("it answers");
        assert_eq!(*made_on.lock().unwrap(), Some(called_on));
        assert_ne!(called_on, std::thread::current().id());
        assert_eq!(name.as_deref(), Some("surface 'deck'"));
        assert_eq!(apart.clear("deck".into()), Ok(()));
        assert!(!fuse.blown());
    }

    /// The node waits for a call no longer than its deadline. The instance is then abandoned: it is asked nothing more,
    /// what it answers later is dropped, and its thread drops it once the call returns.
    #[test]
    fn a_call_that_is_not_answered_in_time_fails_the_instance_and_its_late_answer_is_dropped() {
        let faults = Faults::new();
        let fuse = named("surface 'deck'");
        let mut apart = Apart::make_within(&fuse, QUICK, faulty(&faults)).expect("it is made");
        faults.arm("surface.clear", Fault::Stall(QUICK * 3));
        let began = Instant::now();
        assert_eq!(apart.clear("deck".into()), Err(failed()));
        let waited = began.elapsed();
        assert!(waited >= QUICK && waited < QUICK * 3, "{waited:?}");
        assert!(fuse.blown());
        assert_eq!(
            happened(&fuse),
            "did not answer within 200 ms in surface.clear"
        );
        assert_eq!(happened(&fuse), "", "it is said once");
        // Not asked: it would answer `Ok` if it were.
        assert_eq!(apart.set_brightness("deck".into(), 50), Err(failed()));
        assert_eq!(apart.call("poll", |_| ()), None);
        // Letting go of it does not wait for it.
        let began = Instant::now();
        drop(apart);
        assert!(began.elapsed() < QUICK, "{:?}", began.elapsed());
        assert!(!faults.dropped(), "the call it is in has not returned yet");
        assert!(
            until(|| faults.dropped()),
            "its thread drops it once the call returns"
        );
        assert_eq!(faults.calls(), ["surface.clear", "drop"]);
    }

    /// A panic on the instance's thread fails it as a panic on the node's thread does, and the instance is dropped there
    /// at once.
    #[test]
    fn a_panic_on_the_instances_thread_fails_it_as_a_panic() {
        let faults = Faults::new();
        let fuse = named("surface 'deck'");
        let mut apart = Apart::make_within(&fuse, QUICK, faulty(&faults)).expect("it is made");
        faults.arm("surface.clear", Fault::Panic);
        assert_eq!(apart.clear("deck".into()), Err(failed()));
        assert_eq!(
            happened(&fuse),
            "panicked in surface.clear: made to panic in surface.clear"
        );
        assert!(until(|| faults.dropped()));
        assert_eq!(apart.clear("deck".into()), Err(failed()));
        assert_eq!(faults.calls(), ["surface.clear", "drop"]);
    }

    #[test]
    fn making_an_instance_is_refused_fails_or_is_given_up_as_on_the_nodes_thread() {
        let fuse = named("surface 'deck'");
        let refused = Apart::<Plain>::make_within(&fuse, QUICK, || Err("not here".into()));
        assert_eq!(refused.err().as_deref(), Some("not here"));
        assert!(!fuse.blown(), "a reason the program gives is answered");

        let panicking = || -> Result<Box<Plain>, String> { panic!("no such deck") };
        let mut apart = Apart::make_within(&fuse, QUICK, panicking).expect("one that failed");
        assert_eq!(happened(&fuse), "panicked while it was made: no such deck");
        assert_eq!(apart.clear("deck".into()), Err(failed()));

        let fuse = named("surface 'deck'");
        let slow = || {
            std::thread::sleep(QUICK * 3);
            Ok(Box::new(Plain))
        };
        let began = Instant::now();
        let mut apart = Apart::make_within(&fuse, QUICK, slow).expect("one that failed");
        assert!(began.elapsed() < QUICK * 3, "{:?}", began.elapsed());
        assert_eq!(happened(&fuse), "was not made within 200 ms");
        assert_eq!(apart.clear("deck".into()), Err(failed()));
    }

    /// Letting an instance go waits until its thread has dropped it, so that what it held is free for the next.
    #[test]
    fn letting_an_instance_go_waits_for_its_drop() {
        let faults = Faults::new();
        let fuse = named("surface 'deck'");
        let apart = Apart::make_within(&fuse, QUICK, faulty(&faults)).expect("it is made");
        faults.arm("drop", Fault::Stall(QUICK / 4));
        drop(apart);
        assert!(faults.dropped());
        assert!(!fuse.blown());
    }

    /// The program's hand on an instance reaches it only while the node has it, and a call of the program that is not
    /// answered in time fails it as one of the node does.
    #[test]
    fn the_programs_hand_fails_the_instance_too_and_reaches_nothing_once_it_is_let_go() {
        let faults = Faults::new();
        let fuse = named("surface 'deck'");
        let apart = Apart::make_within(&fuse, QUICK, faulty(&faults)).expect("it is made");
        let hand = apart.hand();
        let strike = |faults: &Faults| {
            let faults = faults.clone();
            move |_: &mut (dyn Surface + 'static)| faults.strike("poll")
        };
        assert_eq!(hand.call("poll", strike(&faults)), Some(()));
        faults.arm("poll", Fault::Stall(QUICK * 2));
        assert_eq!(hand.call("poll", strike(&faults)), None);
        assert_eq!(happened(&fuse), "did not answer within 200 ms in poll");
        assert!(hand.is_held());
        drop(apart);
        assert!(!hand.is_held());
        assert_eq!(hand.call("poll", strike(&faults)), None);
    }
}
