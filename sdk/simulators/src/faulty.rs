//! A plugin that fails on purpose (NF-TEST-1): any source, output or surface, wrapped so that a call the test names
//! panics or stalls, for the tests of how a host contains a plugin that fails (F-PLG-4, ADR 0004).
//!
//! A call is named as the contract names it, `<interface>.<function>`: `output.play`, `surface.set-key-image`,
//! `source.get`, `tree-provider.entries`, and `source.tree` for the Rust accessor of a source's tree; `drop` is the
//! plugin's drop. A call that is not armed is passed to the plugin as it is, so a faulty plugin with nothing armed is
//! the plugin it wraps.

use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_api::output::{Clip, Device as OutputDevice, Output, Overlay, PlayRequest};
use jukelet_plugin_api::source::{AccountState, AuthBegun, AuthError, SignedIn, Source};
use jukelet_plugin_api::surface::{Device as SurfaceDevice, Image, Surface};
use jukelet_plugin_api::tree_provider::{Node, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    AccountId, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture, PlayableForm,
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// What an armed call does instead of answering at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// It panics, with the message `made to panic in <call>`.
    Panic,
    /// It answers as the plugin does after this long, as a plugin that waits for a device or a service that does not
    /// answer; the thread that called waits as long.
    Stall(Duration),
}

/// The hand a test keeps on a faulty plugin once a host has taken it: it arms the calls that fail, and says what the
/// host asked of the plugin and whether the host dropped it. Clones share one hand, also across threads.
#[derive(Debug, Clone, Default)]
pub struct Faults(Arc<Mutex<Armed>>);

#[derive(Debug, Default)]
struct Armed {
    /// The calls armed, in the order they were armed. Each fails once: the first of a name is taken at its next call.
    armed: Vec<(String, Fault)>,
    /// Every call the plugin was made, by its name, in order, those that failed too.
    calls: Vec<String>,
    /// Whether the plugin was dropped.
    dropped: bool,
}

impl Faults {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the next call named `call` fail with `fault`; a call armed twice fails twice, once with each fault.
    pub fn arm(&self, call: &str, fault: Fault) {
        self.armed().armed.push((call.to_owned(), fault));
    }

    /// The calls the plugin was made since it was wrapped, in order.
    pub fn calls(&self) -> Vec<String> {
        self.armed().calls.clone()
    }

    /// Whether the plugin was dropped, as a host drops an instance it no longer uses.
    pub fn dropped(&self) -> bool {
        self.armed().dropped
    }

    /// A lock that a panic of a test, or of this plugin elsewhere, left poisoned holds nothing half done: each change
    /// of it is one push or one assignment.
    fn armed(&self) -> MutexGuard<'_, Armed> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts the call and, if it is armed, fails it. The lock is let go before, so that the panic poisons nothing.
    ///
    /// The wrapped plugin's calls of the contract do this themselves. A test calls it for a call that a program makes
    /// of a plugin itself, outside the contract, as one that polls the plugin's devices, named as the program names it.
    pub fn strike(&self, call: &str) {
        let fault = {
            let mut armed = self.armed();
            armed.calls.push(call.to_owned());
            let at = armed.armed.iter().position(|(armed, _)| armed == call);
            at.map(|at| armed.armed.remove(at).1)
        };
        match fault {
            None => {}
            Some(Fault::Panic) => panic!("made to panic in {call}"),
            Some(Fault::Stall(time)) => std::thread::sleep(time),
        }
    }
}

/// A plugin whose calls a test makes fail ([`Faults`]).
pub struct Faulty<P: ?Sized> {
    faults: Faults,
    plugin: Box<P>,
}

impl<P: ?Sized> Faulty<P> {
    pub fn new(plugin: Box<P>, faults: Faults) -> Self {
        Self { faults, plugin }
    }
}

/// A drop armed to panic, as `drop`, panics as the plugin is dropped, as a plugin that panics in its own drop.
impl<P: ?Sized> Drop for Faulty<P> {
    fn drop(&mut self) {
        self.faults.armed().dropped = true;
        self.faults.strike("drop");
    }
}

impl<P: Output + ?Sized> Output for Faulty<P> {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, Error> {
        self.faults.strike("output.devices");
        self.plugin.devices()
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.faults.strike("output.play");
        self.plugin.play(device, request)
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.faults.strike("output.stop");
        self.plugin.stop(device)
    }

    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.faults.strike("output.pause");
        self.plugin.pause(device)
    }

    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.faults.strike("output.resume");
        self.plugin.resume(device)
    }

    fn announce(&mut self, device: String, clip: Clip, strategy: Overlay) -> Result<(), Error> {
        self.faults.strike("output.announce");
        self.plugin.announce(device, clip, strategy)
    }

    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.faults.strike("output.volume");
        self.plugin.volume(device)
    }

    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.faults.strike("output.set-volume");
        self.plugin.set_volume(device, percent)
    }

    fn join(&mut self, device: String, coordinator: String) -> Result<(), Error> {
        self.faults.strike("output.join");
        self.plugin.join(device, coordinator)
    }

    fn leave(&mut self, device: String) -> Result<(), Error> {
        self.faults.strike("output.leave");
        self.plugin.leave(device)
    }
}

impl<P: Integration + ?Sized> Integration for Faulty<P> {
    fn changed(&mut self, event: String) {
        self.faults.strike("integration.changed");
        self.plugin.changed(event)
    }

    fn answered(&mut self, request: u64, answer: Result<String, String>) {
        self.faults.strike("integration.answered");
        self.plugin.answered(request, answer)
    }

    fn poll(&mut self) {
        self.faults.strike("integration.poll");
        self.plugin.poll()
    }
}

impl<P: Surface + ?Sized> Surface for Faulty<P> {
    fn devices(&mut self) -> Result<Vec<SurfaceDevice>, Error> {
        self.faults.strike("surface.devices");
        self.plugin.devices()
    }

    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        self.faults.strike("surface.set-key-image");
        self.plugin.set_key_image(device, row, column, image)
    }

    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.faults.strike("surface.clear");
        self.plugin.clear(device)
    }

    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.faults.strike("surface.set-brightness");
        self.plugin.set_brightness(device, percent)
    }
}

impl<P: Source + ?Sized> Source for Faulty<P> {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Item>, Error> {
        self.faults.strike("source.roots");
        self.plugin.roots(account)
    }

    fn get(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Item, Error> {
        self.faults.strike("source.get");
        self.plugin.get(id, account)
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.faults.strike("source.children");
        self.plugin.children(id, page, account)
    }

    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.faults.strike("source.forms");
        self.plugin.forms(id, account)
    }

    fn artwork(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Picture, Error> {
        self.faults.strike("source.artwork");
        self.plugin.artwork(id, account)
    }

    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.faults.strike("source.search");
        self.plugin.search(query, kinds, page, account)
    }

    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<AccountId>,
    ) -> Result<(), Error> {
        self.faults.strike("source.set-favourite");
        self.plugin.set_favourite(id, favourite, account)
    }

    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        self.faults.strike("source.accounts");
        self.plugin.accounts()
    }

    fn redirect_address(&mut self) -> Result<Option<String>, Error> {
        self.faults.strike("source.redirect-address");
        self.plugin.redirect_address()
    }

    fn begin_auth(&mut self, account: AccountId, state: String) -> Result<AuthBegun, Error> {
        self.faults.strike("source.begin-auth");
        self.plugin.begin_auth(account, state)
    }

    fn continue_auth(&mut self, account: AccountId, input: String) -> Result<SignedIn, AuthError> {
        self.faults.strike("source.continue-auth");
        self.plugin.continue_auth(account, input)
    }

    fn end_auth(&mut self, account: AccountId) -> Result<(), Error> {
        self.faults.strike("source.end-auth");
        self.plugin.end_auth(account)
    }

    /// The tree of the plugin, if it has one, with its calls armed as the others are.
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        self.faults.strike("source.tree");
        match self.plugin.tree() {
            Some(_) => Some(self),
            None => None,
        }
    }
}

impl<P: Source + ?Sized> TreeProvider for Faulty<P> {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Node>, Error> {
        self.faults.strike("tree-provider.roots");
        (self.plugin.tree()).map_or(Err(Error::NotSupported), |tree| tree.roots(account))
    }

    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<NodePage, Error> {
        self.faults.strike("tree-provider.child-nodes");
        (self.plugin.tree()).map_or(Err(Error::NotSupported), |tree| {
            tree.child_nodes(key, page, account)
        })
    }

    fn entries(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.faults.strike("tree-provider.entries");
        (self.plugin.tree()).map_or(Err(Error::NotSupported), |tree| {
            tree.entries(key, page, account)
        })
    }

    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.faults.strike("tree-provider.entries-by-prefix");
        (self.plugin.tree()).map_or(Err(Error::NotSupported), |tree| {
            tree.entries_by_prefix(key, prefix, page, account)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node as Entry, SimulatedOutput, SimulatedSource, VirtualSurface};
    use jukelet_plugin_api::surface::KeyGrid;
    use jukelet_plugin_api::types::{Encoding, LocalFile};
    use jukelet_sdk::Recorder;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::time::Instant;

    fn source() -> SimulatedSource {
        let file = PlayableForm::LocalFile(LocalFile {
            path: "sam/1.mp3".into(),
            encoding: Encoding::default(),
        });
        SimulatedSource::new(vec![Entry::folder(
            "sam",
            "Sam",
            vec![Entry::track("sam/1", "Episode 1", file)],
        )])
    }

    fn surface() -> VirtualSurface {
        let device = SurfaceDevice {
            id: "deck".into(),
            name: "Deck".into(),
            keys: KeyGrid {
                rows: 1,
                columns: 2,
                image_width: 8,
                image_height: 8,
            },
        };
        VirtualSurface::new(vec![device], Box::new(Recorder::new()))
    }

    #[test]
    fn an_armed_call_panics_once_and_the_others_answer() {
        let faults = Faults::new();
        let mut faulty = Faulty::new(Box::new(source()), faults.clone());
        faults.arm("source.get", Fault::Panic);
        assert!(Source::roots(&mut faulty, None).is_ok());
        let panicked = catch_unwind(AssertUnwindSafe(|| faulty.get("sam".into(), None)));
        let said = panicked.expect_err("the armed call panics");
        assert_eq!(
            said.downcast_ref::<String>().map(String::as_str),
            Some("made to panic in source.get")
        );
        assert_eq!(
            faulty.get("sam".into(), None).map(|item| item.title),
            Ok("Sam".into())
        );
        assert_eq!(faults.calls(), ["source.roots", "source.get", "source.get"]);
    }

    #[test]
    fn a_tree_call_is_armed_on_its_own() {
        let faults = Faults::new();
        let mut faulty = Faulty::new(Box::new(source()) as Box<dyn Source>, faults.clone());
        faults.arm("tree-provider.roots", Fault::Panic);
        let tree = faulty.tree().expect("the simulated source has a tree");
        assert!(catch_unwind(AssertUnwindSafe(|| tree.roots(None))).is_err());
        let tree = faulty.tree().expect("the simulated source has a tree");
        assert!(tree.roots(None).is_ok());
    }

    #[test]
    fn a_stalled_call_answers_after_its_time() {
        let faults = Faults::new();
        let mut faulty = Faulty::new(Box::new(surface()) as Box<dyn Surface>, faults.clone());
        faults.arm("surface.clear", Fault::Stall(Duration::from_millis(30)));
        let began = Instant::now();
        assert_eq!(faulty.clear("deck".into()), Ok(()));
        assert!(began.elapsed() >= Duration::from_millis(30));
        let began = Instant::now();
        assert_eq!(faulty.clear("deck".into()), Ok(()));
        assert!(began.elapsed() < Duration::from_millis(30));
    }

    #[test]
    fn the_hand_says_when_the_plugin_is_dropped() {
        let faults = Faults::new();
        let output = SimulatedOutput::new(Vec::new(), Box::new(Recorder::new()));
        let faulty = Faulty::new(Box::new(output) as Box<dyn Output>, faults.clone());
        assert!(!faults.dropped());
        drop(faulty);
        assert!(faults.dropped());
    }

    #[test]
    fn with_nothing_armed_it_keeps_the_contract_of_the_plugin_it_wraps() {
        let mut faulty = Faulty::new(Box::new(source()), Faults::new());
        jukelet_sdk::source::check(&mut faulty, "nowhere");
        jukelet_sdk::tree::check(&mut faulty, "nowhere");
    }
}
