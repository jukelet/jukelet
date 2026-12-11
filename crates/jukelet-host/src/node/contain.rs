//! The boundary of the linked plugins (F-PLG-4, ADR 0004): a panic in a call of a plugin instance, in making it or in
//! dropping it is caught there, and an instance that panicked in a call is dropped and asked nothing more. Its call is
//! answered as one that failed, and so is every later call, without the plugin. At the next [`Node::pump`] the node
//! says so in its log, once, with the call and what the panic said, and takes what the instance had for gone: the
//! devices of an output or a surface detach, and the items of a source are unavailable.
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
//! WebAssembly in a browser (`wasm32-unknown-unknown`) does, whose Rust aborts on every panic. A plugin call that
//! hangs is not contained here: it holds the node's thread until it returns.

use super::Node;
use jukelet_core::Input;
use jukelet_domain::id::{ConfigKey, ItemId};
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
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

/// What a call of an instance that failed is answered, now and later, without the plugin.
pub(super) const FAILED: &str = "the plugin failed and is asked nothing until it is made anew";

fn failed() -> PluginError {
    PluginError::Other(FAILED.into())
}

/// Whether a line of the log only says that a call met an instance that failed, as one that a call of the node logs
/// with the error it was answered: the failure is said once, when the node contains it, and not again by every call
/// that met it.
pub(super) fn repeats_a_failure(line: &str) -> bool {
    line.contains(FAILED)
}

/// Why an instance failed: the call it panicked in, by its name in the contract or as the program names its own, and
/// what the panic said.
pub(super) struct Failure {
    call: &'static str,
    said: String,
}

impl Failure {
    /// What the log says of `what`, an instance that the configuration let go and that failed before, or in a call
    /// that let it go, as stopping what its devices played.
    pub(super) fn let_go(self, what: &str) -> String {
        let Self { call, said } = self;
        format!("{what} panicked in {call}: {said}; the configuration let it go")
    }
}

/// Whether an instance failed, which the node and the program that made it share: a panic in a call of either blows
/// it, and the instance is asked nothing more by either.
#[derive(Clone, Default)]
pub struct Fuse(Rc<RefCell<Blown>>);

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
        match catch_unwind(AssertUnwindSafe(make)) {
            Ok(answer) => Some(answer),
            Err(payload) => {
                self.blow(call, &*payload);
                quietly(move || drop(payload));
                None
            }
        }
    }

    /// Whether the instance failed: it is asked nothing until the node makes it anew, with a new fuse.
    pub fn blown(&self) -> bool {
        matches!(*self.0.borrow(), Blown::Yes(_))
    }

    fn blow(&self, call: &'static str, payload: &(dyn Any + Send)) {
        let said = said(payload);
        *self.0.borrow_mut() = Blown::Yes(Some(Failure { call, said }));
    }

    /// Why the instance failed, once, so that the node says it once.
    fn take(&self) -> Option<Failure> {
        match &mut *self.0.borrow_mut() {
            Blown::Yes(failure) => failure.take(),
            Blown::No => None,
        }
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
    /// panic in its drop is let go as well, as nothing of the node depends on it.
    fn let_go(&mut self) {
        let plugin = self.plugin.take();
        quietly(move || drop(plugin));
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
        match catch_unwind(AssertUnwindSafe(|| make(plugin))) {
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
/// the instance itself: a panic in it is the reason why there is none, as any other the program gives.
pub(super) fn made<P: ?Sized>(
    fuse: Fuse,
    make: impl FnOnce(&Fuse) -> Result<Box<P>, String>,
) -> Result<Contained<P>, String> {
    match catch_unwind(AssertUnwindSafe(|| make(&fuse))) {
        Ok(made) => made.map(|plugin| Contained::new(plugin, fuse)),
        Err(payload) => {
            let said = said(&*payload);
            quietly(move || drop(payload));
            Err(format!("it panicked while it was made: {said}"))
        }
    }
}

/// Runs `run` and lets a panic in it go. What the panic carries is forgotten rather than dropped, as dropping it could
/// panic again.
fn quietly(run: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(run)) {
        std::mem::forget(payload);
    }
}

/// What a panic said: its message, which `panic!` gives as text; a panic that carries something else said nothing.
fn said(payload: &(dyn Any + Send)) -> String {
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

    fn begin_auth(&mut self, account: AccountId) -> Result<AuthBegun, PluginError> {
        self.ask("source.begin-auth", |source| source.begin_auth(account))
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

/// What follows a failure, until the node makes the instance anew: it starts again, or a change of the configuration
/// changes the instance.
const UNTIL: &str =
    "It is asked nothing more until the node starts again or the configuration changes it";

impl Node {
    /// Says each instance that failed since this was last done, and takes what it had for gone.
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
        for (key, failure) in sources {
            self.source_failed(key, failure);
        }
        for (number, failure) in outputs {
            self.output_failed(number, failure);
        }
        for (number, failure) in surfaces {
            self.surface_failed(number, failure);
        }
    }

    /// The items the configuration places of a source that failed are unavailable, as items it does not have, and are
    /// not shown as the cache kept them: they are described at once, which a source that failed is not asked for.
    ///
    /// The entries of its lists that the node shows keep their tiles: they play from the forms their list gave, as
    /// they do while their source is out of reach, and one that needs its source to play is refused when pressed.
    fn source_failed(&mut self, key: ConfigKey, Failure { call, said }: Failure) {
        let Some(source) = self.sources.get(&key) else {
            return;
        };
        self.log.push(format!(
            "source '{key}' (plugin '{}') panicked in {call}: {said}. {UNTIL}, and its items are unavailable \
             meanwhile",
            source.instance.plugin
        ));
        let config = &self.config;
        let items: Vec<ItemId> = (self.placed.iter())
            .filter(|(_, at)| {
                config
                    .items
                    .get(**at)
                    .is_some_and(|item| item.source == key)
            })
            .map(|(id, _)| *id)
            .collect();
        self.describe_some(&items);
    }

    /// The devices of an output that failed detach: a press that would play on them is refused, as on a device that
    /// is gone, and the core ends what played there. What a device was playing is not stopped, as nothing is left to
    /// stop it: a stream may go on until the output is made anew, which the log says.
    fn output_failed(&mut self, number: usize, Failure { call, said }: Failure) {
        let Some(output) = self.outputs.get_mut(&number) else {
            return;
        };
        let devices = std::mem::take(&mut output.devices);
        output.declared.clear();
        self.log.push(format!(
            "output '{}' (plugin '{}') panicked in {call}: {said}. {UNTIL}: its devices count as gone, and what they \
             were playing may go on, as nothing stops it until the output is made anew",
            output.key, output.instance.plugin
        ));
        for (_, device) in devices {
            self.step(Input::OutputDetached { output: device });
        }
    }

    /// The devices of a surface that failed detach, as devices that are unplugged; they may keep showing what they
    /// were sent last, as nothing is left to clear them.
    fn surface_failed(&mut self, number: usize, Failure { call, said }: Failure) {
        let Some(surface) = self.surfaces.get_mut(&number) else {
            return;
        };
        let devices = std::mem::take(&mut surface.devices);
        self.log.push(format!(
            "surface '{}' of station '{}' (plugin '{}') panicked in {call}: {said}. {UNTIL}: its devices count as \
             gone",
            surface.place, surface.station, surface.instance.plugin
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(
            (failure.call, failure.said.as_str()),
            ("surface.clear", "dark")
        );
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
        assert_eq!(failure.said, "no devices for you");
        let mut other = contained(Panicking);
        assert_eq!(
            other.set_key_image("deck".into(), 0, 0, image()),
            Err(failed())
        );
        let failure = other.take_failure().expect("the failure is kept");
        assert_eq!(failure.said, "it said nothing in words");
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
        assert_eq!(
            (failure.call, failure.said.as_str()),
            ("poll", "unreadable")
        );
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
    fn a_panic_while_an_instance_is_made_is_why_there_is_none() {
        let panicked = made::<dyn Surface>(Fuse::default(), |_| panic!("no such deck"));
        assert_eq!(
            panicked.err().as_deref(),
            Some("it panicked while it was made: no such deck")
        );
        let refused = made::<dyn Surface>(Fuse::default(), |_| Err("not here".into()));
        assert_eq!(refused.err().as_deref(), Some("not here"));
    }
}
