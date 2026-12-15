//! The plugins this program is built with (ADR 0004): linked into the binary, and handed to the node by the
//! name a configuration calls them.

use jukelet_api::config::{Change, Edit, Overridden, Steps};
use jukelet_api::error::Error as Refused;
use jukelet_api::node::DeviceKind;
use jukelet_domain::id::{ConfigKey, Slug};
use jukelet_host::config::editor::{Editor, Stepped};
use jukelet_host::config::schema::Declared;
use jukelet_host::config::watch::Watcher;
use jukelet_host::config::{Config, SourceInstance};
use jukelet_host::identity::SignIns;
use jukelet_host::node::{
    Apart, Author, Configuration, Findable, Finding, FoundDevice, Fuse, Hand, LARGEST_KEY, Node,
    Plugins, Settings, TakeBack,
};
use jukelet_host::server::Tick;
use jukelet_plugin_api::host_api::HostApi;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_api::output::{
    AcceptedForms, AnnounceStrategies, Device as OutputDevice, Output,
};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as SurfaceDevice, KeyGrid, Surface};
use jukelet_plugin_local_files::LocalFiles;
use jukelet_plugin_local_output::LocalOutput;
use jukelet_plugin_mqtt::{Mqtt, Said};
use jukelet_plugin_podcasts::Podcasts;
use jukelet_plugin_radio::Radio;
use jukelet_plugin_simulators::settings::{
    SimulatedIntegrationSettings, SimulatedOutputSettings, VirtualSurfaceSettings,
};
use jukelet_plugin_simulators::{SimulatedIntegration, SimulatedOutput, VirtualSurface};
use jukelet_plugin_sonos::Sonos;
#[cfg(feature = "spotify")]
use jukelet_plugin_spotify::{
    accounts::{Account as SpotifyAccount, Accounts},
    client::Client,
    connect::Connect,
    limits::Limits,
    settings::{ConnectSettings, SourceSettings},
    sign_in::{App, Hosts},
};
use jukelet_plugin_streamdeck::StreamDeck;
use jukelet_plugin_streamdeck::hid::System;
use std::cell::RefCell;
#[cfg(feature = "spotify")]
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The linked plugins: `local-files`, `radio`, `podcasts`, `spotify`, `local-output`, `simulated-output`, `sonos`,
/// `spotify-connect`, `virtual-surface`, `streamdeck` and `simulated-integration`. `spotify` and `spotify-connect` are
/// linked only with the feature `spotify`, on by default (D168): a build without it refuses them by name.
///
/// Each instance is made on a thread of its own and called there with a deadline ([`Apart`], ADR 0042). The node owns
/// the instances. This list only knows them, so that an instance which a changed configuration drops is gone, and its
/// device with it. It polls those it polls through the hand it keeps on them, on their threads, as the node calls
/// them, so that a poll that panics or does not answer in time is contained as one of the node's calls is (F-PLG-4):
/// the node drops the instance.
#[derive(Default)]
pub struct Linked {
    /// The simulated outputs that exist, so that the program can let their time pass, each with the clock of its
    /// position if its settings ask for one.
    simulated: RefCell<Vec<Simulated>>,
    /// The Stream Deck plugins that exist, so that the program can have their keys read.
    decks: RefCell<Vec<Hand<StreamDeck<System>>>>,
    /// The Sonos plugins that exist, so that what their speakers did reaches the node.
    speakers: RefCell<Vec<Hand<Sonos>>>,
    /// The node's own audio outputs, so that what they played reaches the node.
    sound: RefCell<Vec<Hand<LocalOutput>>>,
    /// Where the sign-ins of the accounts of sources are kept; in the program's memory unless it was given a state
    /// folder ([`Linked::keeping`]).
    sign_ins: SignIns,
    /// The count of requests of each app of the household at Spotify, by its client ID: every source and every
    /// account of one app counts into one, as the service does.
    #[cfg(feature = "spotify")]
    spotify_apps: RefCell<HashMap<String, Limits>>,
    /// Whether the system's clock is never to be trusted (ADR 0018), as the node is told.
    untrusted_clock: bool,
    /// The accounts of the Spotify sources, by the key of the source and of the account, each with the app it
    /// was made for. A source is made again whenever its part of the configuration changes, while the one before
    /// may still be answering: an account that stays is given to the new source as it is, with its one client,
    /// the tokens its store did not take and a sign-in under way. Two clients of one account would each renew
    /// with the refresh token the other had just spent. The accounts of a source that the configuration no
    /// longer has leave the map at the node's next step ([`Linked::ticker`]).
    #[cfg(feature = "spotify")]
    spotify_accounts: RefCell<HashMap<(String, String), (App, SpotifyAccount)>>,
    /// The keys of the accounts of each Spotify source, by the key of the source, in the order of the
    /// source: the order in which a Spotify Connect output takes them; and its default account.
    #[cfg(feature = "spotify")]
    spotify_order: RefCell<HashMap<String, AccountsOf>>,
    /// The Spotify Connect outputs that exist, so that their sources' accounts reach them and what their devices
    /// did reaches the node.
    #[cfg(feature = "spotify")]
    connects: RefCell<Vec<ConnectOf>>,
    /// Whether the Spotify sources speak to the demo's made-up service in place of Spotify's.
    #[cfg(feature = "spotify")]
    made_up_service: bool,
}

/// What a build without the feature `spotify` says of the plugins `spotify` and `spotify-connect`.
#[cfg(not(feature = "spotify"))]
const NO_SPOTIFY: &str =
    "this program was built without the Spotify plugins (the feature `spotify` of jukeletd)";

#[cfg(feature = "spotify")]
/// A Spotify Connect output with the key of the source whose accounts it plays with.
struct ConnectOf {
    connect: Hand<Connect>,
    source: String,
    /// What the log last said of why the output has no accounts, so that it says it once until that changes.
    said: Option<String>,
}

/// The keys of a Spotify source's accounts in its order, and its default account.
#[cfg(feature = "spotify")]
type AccountsOf = (Vec<String>, Option<String>);

/// What a Spotify Connect output is handed: the accounts of its source with their clients, and the default
/// account.
#[cfg(feature = "spotify")]
type Handout = (Hand<Connect>, Vec<(String, Client)>, Option<String>);

/// What the program keeps of sign-ins, for the node's notices and for removing one that nothing uses (D181).
pub struct SignInsKept(pub Rc<Linked>);

impl jukelet_host::node::KeptSignIns for SignInsKept {
    fn kept(&self) -> Result<Vec<jukelet_host::node::KeptSignIn>, String> {
        Ok((self.0.sign_ins.kept()?.into_iter())
            .map(|(source, account)| {
                let named = (source, account);
                let of_another_app = self.0.of_another_app(&named);
                jukelet_host::node::KeptSignIn {
                    source: named.0,
                    account: named.1,
                    of_another_app,
                }
            })
            .collect())
    }

    fn forget(&self, source: &str, account: &str) -> Result<bool, String> {
        self.0.sign_ins.forget(source, account)
    }
}

#[cfg(feature = "spotify")]
/// The sign-ins of the accounts of one source, as the Spotify plugin keeps the tokens of an account.
struct SignInsOf {
    sign_ins: SignIns,
    /// The key of the source's instance in the configuration.
    source: String,
}

#[cfg(feature = "spotify")]
impl jukelet_plugin_spotify::tokens::TokenStore for SignInsOf {
    fn load(&self, account: &str) -> Result<Option<String>, String> {
        self.sign_ins.load(&self.source, account)
    }

    fn save(&mut self, account: &str, text: &str) -> Result<(), String> {
        self.sign_ins.save(&self.source, account, text)
    }

    fn clear(&mut self, account: &str) -> Result<(), String> {
        self.sign_ins.clear(&self.source, account)
    }

    fn ends_with_the_program(&self) -> Option<String> {
        (!self.sign_ins.lasting())
            .then(|| "the node has no state folder to keep it in; one is given with --state".into())
    }
}

/// The node's HTTPS client as the Spotify plugin asks with it (ADR 0031): the plugin makes no connection of its
/// own. Every request it sends is counted in `requests`, the count of its source.
#[cfg(feature = "spotify")]
fn spotify_exchange(
    requests: &jukelet_host::http::Requests,
) -> jukelet_plugin_spotify::http::Exchange {
    use jukelet_plugin_spotify::http::{Method, Request, Response};
    let requests = requests.clone();
    Arc::new(move |request: &Request| {
        use jukelet_host::http::Method as Sent;
        let answer = requests
            .exchange(&jukelet_host::http::Outgoing {
                method: match request.method {
                    Method::Get => Sent::Get,
                    Method::Post => Sent::Post,
                    Method::Put => Sent::Put,
                    Method::Delete => Sent::Delete,
                },
                url: request.url.clone(),
                headers: request.headers.clone(),
                body: request.body.clone(),
            })
            .map_err(|failed| failed.kind)?;
        Ok(Response {
            status: answer.status,
            headers: answer.headers,
            body: answer.body,
        })
    })
}

#[cfg(feature = "spotify")]
/// The time in seconds since 1970, as the system has it.
fn seconds_now() -> u64 {
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
        .map_or(0, |since| since.as_secs())
}

/// A simulated output that the program knows, with the clock of its position if it has one.
type Simulated = (Hand<SimulatedOutput>, Option<Clock>);

/// What makes an instance on its thread: made on the node's thread of what the configuration says, so that a mistake
/// in it is answered there, and run on the instance's thread ([`Apart::make`]).
type Maker<P> = Box<dyn FnOnce() -> Result<Box<P>, String> + Send>;

/// The instances of a list that the node still has; those it let go leave the list.
fn alive<T: ?Sized>(list: &RefCell<Vec<Hand<T>>>) -> Vec<Hand<T>> {
    let mut list = list.borrow_mut();
    list.retain(Hand::is_held);
    list.clone()
}

/// Polls each instance of a list that the node still has, on its thread, and says what it logged.
fn poll_each<T: ?Sized>(list: &RefCell<Vec<Hand<T>>>, poll: fn(&mut T) -> Vec<String>) {
    for hand in alive(list) {
        for line in hand.call("poll", poll).into_iter().flatten() {
            crate::say(&line);
        }
    }
}

impl Linked {
    /// The plugins of a node that keeps the sign-ins of its sources with the identity data of this state folder
    /// (F-CFG-10); without a folder they are kept in memory and end with the program.
    pub fn keeping(state: Option<&Path>) -> Self {
        Self {
            sign_ins: state.map(SignIns::in_folder).unwrap_or_default(),
            ..Self::default()
        }
    }

    /// The plugins of the demo, whose Spotify sources speak to the made-up service of [`crate::made_up`] if
    /// `made_up` says so; a program without the Spotify plugin has no such sources.
    #[must_use]
    pub fn with_made_up_service(self, made_up: bool) -> Self {
        #[cfg(feature = "spotify")]
        return Self {
            made_up_service: made_up,
            ..self
        };
        #[cfg(not(feature = "spotify"))]
        {
            let _ = made_up;
            self
        }
    }

    /// The plugins with the system's clock never trusted, if `untrusted`: what a plugin reads off the clock and
    /// keeps, as the time of a sign-in, is then kept as unsure.
    #[must_use]
    pub fn with_untrusted_clock(mut self, untrusted: bool) -> Self {
        self.untrusted_clock = untrusted;
        self
    }

    /// Whether the kept sign-in of an account is of another app than its source runs with. Whose tokens they are
    /// is the plugin's to say, for an account one of its sources has.
    #[cfg(feature = "spotify")]
    fn of_another_app(&self, named: &(String, String)) -> bool {
        (self.spotify_accounts.borrow().get(named))
            .is_some_and(|(_, account)| account.client().keeps_another_apps())
    }

    /// Without the Spotify plugin no source has accounts whose tokens could be of another app.
    #[cfg(not(feature = "spotify"))]
    fn of_another_app(&self, _named: &(String, String)) -> bool {
        false
    }
}

#[cfg(feature = "spotify")]
impl Linked {
    /// The source `spotify`, with the settings `client-id`, the client ID of the app the household registered with
    /// the service, and, both optional, `redirect`, the redirect address registered for the app if it is not the
    /// project's, and `audiobooks`, whether the account's market has audiobooks (D177). It has the accounts the
    /// configuration gives the instance, at least one.
    fn spotify(
        &self,
        key: &ConfigKey,
        instance: &SourceInstance,
        requests: &jukelet_host::http::Requests,
    ) -> Result<Maker<dyn Source>, String> {
        let (app, audiobooks) = SourceSettings::read(&instance.settings)?;
        let Some(default) = instance.default_account() else {
            return Err(
                "the source has no accounts: `accounts` names at least one, as `accounts: { family: {} }`"
                    .into(),
            );
        };
        let limits = (self.spotify_apps.borrow_mut())
            .entry(app.client_id.clone())
            .or_default()
            .clone();
        let (hosts, exchange) = match self.made_up_service {
            true => (crate::made_up::hosts(), crate::made_up::exchange()),
            false => (Hosts::default(), spotify_exchange(requests)),
        };
        // The time of a sign-in is trusted when the system says its clock is synchronised, as the node's is.
        let clock = match self.untrusted_clock {
            true => jukelet_host::clock::SystemClock::untrusted(),
            false => jukelet_host::clock::SystemClock::new(),
        };
        let sure: jukelet_plugin_spotify::client::Sure = Arc::new(move || {
            use jukelet_host::clock::Clock as _;
            clock.read().synchronised
        });
        // The default account is the one the configuration names, or the only account there is.
        let keys: Vec<String> = (instance.accounts.keys())
            .map(ToString::to_string)
            .collect();
        let default_account = Some(default.to_string());
        (self.spotify_order.borrow_mut()).insert(key.to_string(), (keys, default_account));
        let mut known = self.spotify_accounts.borrow_mut();
        // An account the configuration no longer names for the source is not kept here: named again later, it
        // is a new one. What the store keeps of its sign-in is not touched.
        let of_source = key.to_string();
        known.retain(|(source, account), _| {
            *source != of_source
                || (instance.accounts.keys()).any(|named| named.as_str() == account)
        });
        let accounts: Vec<(String, SpotifyAccount)> = (instance.accounts.keys())
            .map(|account| {
                let named = (key.to_string(), account.to_string());
                // The account as it is, unless it was made for another app: tokens are an app's.
                if let Some((_, account)) = known.get(&named).filter(|(of, _)| *of == app) {
                    return (named.1, account.clone());
                }
                let client = Client::new(
                    app.clone(),
                    hosts.clone(),
                    account.as_str(),
                    exchange.clone(),
                    Arc::new(seconds_now),
                    Box::new(SignInsOf {
                        sign_ins: self.sign_ins.clone(),
                        source: key.to_string(),
                    }),
                    limits.clone(),
                )
                .sure_when(sure.clone());
                let account = SpotifyAccount::new(client);
                known.insert(named.clone(), (app.clone(), account.clone()));
                (named.1, account)
            })
            .collect();
        // The random bytes of a sign-in's proof key and state are the system's.
        let random: jukelet_plugin_spotify::accounts::Random =
            Arc::new(|bytes: &mut [u8]| jukelet_host::identity::random(bytes));
        let default = default.to_string();
        Ok(Box::new(move || {
            let source = Accounts::new(accounts, &default, random)?.with_audiobooks(audiobooks);
            Ok(Box::new(source) as Box<dyn Source>)
        }))
    }

    /// Lets go of the Spotify accounts of sources that this configuration does not have, or has with another
    /// plugin: a source taken out or given another key, however the configuration came to change. A source
    /// written again under the key later starts with new accounts. What the store keeps is not touched.
    fn forget_accounts_but_of<'a>(
        &self,
        sources: impl Iterator<Item = (&'a ConfigKey, &'a SourceInstance)> + Clone,
    ) {
        (self.spotify_order.borrow_mut()).retain(|source, _| {
            (sources.clone()).any(|(key, instance)| {
                key.to_string() == *source && instance.plugin.as_str() == "spotify"
            })
        });
        let mut known = self.spotify_accounts.borrow_mut();
        if known.is_empty() {
            return;
        }
        known.retain(|(source, _), _| {
            (sources.clone()).any(|(key, instance)| {
                key.to_string() == *source && instance.plugin.as_str() == "spotify"
            })
        });
    }

    /// Hands each Spotify Connect output the accounts of its source as they are now, and what its devices did to the
    /// node. A source made again keeps the clients of the accounts that stay, so an output is handed them anew
    /// only when an account came, went or signed in.
    fn tend_connects(&self) {
        for (connect, accounts, default) in self.handouts() {
            let said = connect.call("poll", move |connect| {
                connect.accounts(accounts);
                connect.default_account(default);
                connect.poll();
                connect.take_log()
            });
            for line in said.into_iter().flatten() {
                crate::say(&line);
            }
        }
    }

    /// What each Spotify Connect output is handed. The first output over a source has its accounts; a further
    /// one over the same source has none, since both would read the same players and show the same devices twice,
    /// and the log says why once. Whether a source is one of the plugin `spotify` is known only here, when the
    /// program has made it: the configuration's check does not make plugins, and the log says it.
    fn handouts(&self) -> Vec<Handout> {
        let mut connects = self.connects.borrow_mut();
        connects.retain(|of| of.connect.is_held());
        let mut served: Vec<String> = Vec::new();
        let mut handouts = Vec::new();
        for ConnectOf {
            connect,
            source,
            said,
        } in connects.iter_mut()
        {
            let mut accounts = self.accounts_of(source);
            let why = match (served.contains(source), accounts.is_empty()) {
                (true, _) => Some(format!(
                    "a second Spotify Connect output over the source '{source}' has no devices: one output shows \
                     the devices of a source's accounts"
                )),
                (false, true) => Some(format!(
                    "the Spotify Connect output plays with the accounts of the source '{source}', which is no \
                     Spotify source with accounts: it has no devices"
                )),
                (false, false) => None,
            };
            if why.is_some() {
                accounts.clear();
                if *said != why {
                    crate::say(why.as_deref().unwrap_or_default());
                }
            }
            *said = why;
            served.push(source.clone());
            let default = (self.spotify_order.borrow().get(source.as_str()))
                .and_then(|(_, default)| default.clone());
            handouts.push((connect.clone(), accounts, default));
        }
        handouts
    }

    /// The accounts of a Spotify source in the order the source has them, each with its client.
    fn accounts_of(&self, source: &str) -> Vec<(String, Client)> {
        let known = self.spotify_accounts.borrow();
        let order = self.spotify_order.borrow();
        (order.get(source).into_iter().flat_map(|(keys, _)| keys))
            .filter_map(|account| {
                let (_, of) = known.get(&(source.to_owned(), account.clone()))?;
                Some((account.clone(), of.client()))
            })
            .collect()
    }
}

impl Linked {
    /// What the program does each time the node wakes up: every simulated output takes one step of its
    /// transport, the keys of every Stream Deck are read, what Sonos speakers and Spotify Connect devices did is
    /// handed over, a configuration that changed on disk is applied, and what the node and then the plugins logged is
    /// printed, with what the node has to say on the console.
    ///
    /// The plugins go with it: a changed configuration may need new instances of them. The node, which this runs
    /// on, asks for them, and each is made on a thread of its own ([`Apart::make`]).
    ///
    /// `noted` is what the node said last of its packs ([`jukelet_host::config::Running::notes`]), when it started
    /// and after each change, of the files or through the API ([`Changes::noted`]): a change says only the lines
    /// that changed.
    ///
    /// `editor`, if the node's configuration is changed through the API, records in the history of the configuration
    /// what a person changed in its documents, once the node applies it.
    pub fn ticker(
        self: Rc<Self>,
        watcher: Option<Rc<Watcher>>,
        noted: Noted,
        editor: Option<Shared>,
    ) -> Tick {
        Box::new(move |node: &mut Node| {
            // What the node logged came before what its plugins did since: a press it handled at the end of the last
            // round is followed by what an output did with it, and what an output reported is handled after this.
            for line in node.take_lines() {
                crate::say(&line);
            }
            // A setup code made anew is said where the first was, on the console too.
            let console = node.take_console();
            if !console.is_empty() {
                crate::print_console(console);
            }
            let mut simulated = self.simulated.borrow_mut();
            simulated.retain(|(output, _)| output.is_held());
            for (output, clock) in simulated.iter_mut() {
                // The clock goes to the output's thread and back.
                let mut moved = clock.take();
                let ticked = output.call("tick", move |output| {
                    output.tick();
                    if let Some(clock) = &mut moved {
                        clock.tick(output, Instant::now());
                    }
                    moved
                });
                if let Some(ticked) = ticked {
                    *clock = ticked;
                }
            }
            drop(simulated);
            poll_each(&self.decks, |deck| {
                deck.poll();
                deck.take_log()
            });
            poll_each(&self.speakers, |speakers| {
                speakers.poll();
                speakers.take_log()
            });
            #[cfg(feature = "spotify")]
            self.tend_connects();
            poll_each(&self.sound, |sound| {
                sound.poll();
                sound.take_log()
            });
            while let Some(outcome) = watcher.as_ref().and_then(|watcher| watcher.next()) {
                let (lines, applied) = changed(node, &self, outcome, &mut noted.borrow_mut());
                for line in lines {
                    crate::say(&line);
                }
                // What a person wrote is a step of the history once it runs.
                if applied && let Some(editor) = &editor {
                    let keep = node.config().configuration_history;
                    match editor.borrow_mut().noticed_on_disk(keep) {
                        Ok(Some(line)) => crate::say(&line),
                        Ok(None) => {}
                        Err(error) => crate::say(&format!(
                            "the edit of the configuration's documents was not recorded in its history: {}",
                            error.message
                        )),
                    }
                }
            }
            #[cfg(feature = "spotify")]
            self.forget_accounts_but_of(node.config().sources.iter());
            // An instance that failed is made anew once its wait is over, by the plugins that made it.
            node.make_anew(&*self);
        })
    }
}

/// What the node said last of the packs it runs, shared by what applies a change of the files and what applies one
/// through the API, so that neither says again what the other said.
pub type Noted = Rc<RefCell<Vec<String>>>;

/// What changes the household's configuration documents, shared by what changes them through the API and what applies
/// a change of the files, which records a person's edit in the history.
pub type Shared = Rc<RefCell<Editor>>;

/// What changes the node's configuration through the API (ADR 0044): the household's documents on disk and their
/// history, the plugins a changed configuration may need, and the watcher of the files, which is told what the program
/// wrote itself.
pub struct Changes {
    pub editor: Shared,
    pub plugins: Rc<Linked>,
    pub watcher: Rc<Watcher>,
    /// What the node said last of its packs: a change through the API may choose the source a pack plays from, or
    /// meet a pack put in place since the files were last looked at, which the watcher then finds nothing new in.
    pub noted: Noted,
    /// What was last listed as overridden, and the configuration the node ran then. A page asks for the list
    /// whenever its surface is redrawn; the files are read for it only when the configuration has changed.
    pub listed: Option<(Config, Overridden)>,
}

impl Changes {
    /// After a change the node applied: tells the watcher what the files say now, and says what changed.
    fn made(&mut self, (layers, running): jukelet_host::config::editor::Made, what: &str) {
        self.watcher.expect(layers);
        // An override that changes nothing changes the list and not the configuration.
        self.listed = None;
        crate::say(what);
        for line in packs_said(&running, &mut self.noted.borrow_mut()) {
            crate::say(&line);
        }
    }
}

impl Configuration for Changes {
    fn change(
        &mut self,
        node: &mut Node,
        change: &Change,
        author: Author,
    ) -> Result<Option<Stepped>, Refused> {
        let (made, stepped) =
            self.editor
                .borrow_mut()
                .change_stepped(node, &*self.plugins, change, author)?;
        self.made(
            made,
            "the configuration was changed through the API and applied",
        );
        Ok(stepped)
    }

    fn preview(
        &mut self,
        node: &Node,
        edits: &[Edit],
    ) -> Result<jukelet_host::node::Previewed, Refused> {
        self.editor.borrow().preview(node, edits)
    }

    fn written(&mut self, _: &Node) -> Result<jukelet_host::config::commands::Layered, Refused> {
        self.editor.borrow().written()
    }

    fn overrides(&mut self, node: &Node) -> Result<Overridden, Refused> {
        if let Some((config, listed)) = &self.listed
            && config == node.config()
        {
            return Ok(listed.clone());
        }
        let listed = self.editor.borrow().overrides()?;
        self.listed = Some((node.config().clone(), listed.clone()));
        Ok(listed)
    }

    fn current(&mut self, node: &Node) -> Result<jukelet_api::config::Current, Refused> {
        let kept = node.config().configuration_history;
        self.editor.borrow().current(kept)
    }

    fn history(&mut self, node: &Node, after: Option<&str>) -> Result<Steps, Refused> {
        let kept = node.config().configuration_history;
        self.editor.borrow().history(kept, after)
    }

    fn last_step(
        &mut self,
        who: &jukelet_api::audit::Who,
        session: Option<&str>,
    ) -> Result<(String, Vec<Vec<String>>), Refused> {
        self.editor.borrow().last_step(who, session)
    }

    fn take_back(
        &mut self,
        node: &mut Node,
        steps: TakeBack,
        author: Author,
    ) -> Result<(), Refused> {
        let made = self
            .editor
            .borrow_mut()
            .take_back(node, &*self.plugins, &steps, author)?;
        self.made(
            made,
            "a change of the configuration was taken back and the result applied",
        );
        Ok(())
    }

    fn folder(&self) -> Option<std::path::PathBuf> {
        Some(self.editor.borrow().folder())
    }

    fn delete_history(&mut self, node: &Node) -> Result<(), Refused> {
        let keep = node.config().configuration_history;
        self.editor.borrow_mut().delete_history(keep)?;
        crate::say("the history of the configuration was deleted");
        Ok(())
    }
}

/// Applies a configuration that changed on disk, as a whole or not at all (S-25), and says in lines for the
/// log what became of it. A configuration that is not valid, or that the node cannot apply, changes nothing.
/// Of what the node says of the packs it runs, only the lines that `noted`, what it said last, does not hold are said,
/// as a change of a household's file mostly leaves them as they were.
fn changed(
    node: &mut Node,
    plugins: &Linked,
    outcome: jukelet_host::config::watch::Outcome,
    noted: &mut Vec<String>,
) -> (Vec<String>, bool) {
    const KEPT: &str = "the configuration changed and was not applied; the node runs as before";
    // What the node refuses is not in the text of a document: a plugin the program does not have, a device
    // that cannot be opened. The same text is not tried again, so the line says what brings another try.
    const REFUSED: &str = "the configuration changed and the node could not apply it; it runs as before, \
                           and tries again when a file changes";
    let with = |first: &str, reasons: Vec<String>| {
        let reasons = reasons.into_iter().map(|reason| format!("  {reason}"));
        (
            std::iter::once(first.to_string()).chain(reasons).collect(),
            false,
        )
    };
    match outcome {
        Err(problems) => with(KEPT, problems.iter().map(ToString::to_string).collect()),
        Ok(running) => {
            let said: Vec<String> = match node.apply(&running.config, plugins) {
                Ok(true) => vec!["the configuration changed and was applied".into()],
                // The files say again what runs: after a change that was not applied and was taken back.
                Ok(false) => vec!["the configuration is the one that runs".into()],
                Err(reasons) => return with(REFUSED, reasons),
            };
            let said = said
                .into_iter()
                .chain(packs_said(&running, noted))
                .collect();
            (said, true)
        }
    }
}

/// What a configuration that the node applied says of its packs: every pack left out, and of what is said of those
/// that run, the lines that `noted`, what was said last, does not hold. `noted` is then what is said now.
fn packs_said(running: &jukelet_host::config::Running, noted: &mut Vec<String>) -> Vec<String> {
    let left_out = (running.left_out.iter()).flat_map(|left_out| left_out.lines());
    let notes = (running.notes.iter())
        .filter(|line| !noted.contains(line))
        .cloned();
    let said = left_out.chain(notes).collect();
    noted.clone_from(&running.notes);
    said
}

impl Linked {
    /// `local-files` with `settings: { roots: [<folder>] }`. One folder for now. `radio`, with the optional settings
    /// `stations: [{ key, name, url }]` and `directory`: `true` (without it), `false`, or the address of a
    /// radio-browser server; the directory is read with the node's HTTPS client (ADR 0031). `podcasts`, with the
    /// settings `feeds: [{ key, url, name }]`, `name` optional, and the optional `every`, how often a feed is read
    /// again, as `30m` or `2h` (`1h` without it); the feeds are read with the node's HTTPS client too, with the larger
    /// limits of a feed.
    /// The requests a plugin sends through the node's client are counted in `requests`.
    fn counted_source(
        &self,
        plugin: &Slug,
        settings: &Settings,
        requests: &jukelet_host::http::Requests,
    ) -> Result<Maker<dyn Source>, String> {
        match plugin.as_str() {
            #[cfg(feature = "spotify")]
            "spotify" => Err("the source 'spotify' is made with its accounts".into()),
            #[cfg(not(feature = "spotify"))]
            "spotify" => Err(NO_SPOTIFY.into()),
            "radio" => {
                let jukelet_plugin_radio::Configured {
                    stations,
                    directory,
                } = jukelet_plugin_radio::SettingsDocument::read(settings)?;
                let counted = requests.clone();
                let fetch: jukelet_plugin_radio::Fetch =
                    std::sync::Arc::new(move |url: &str| counted.fetch(url));
                Ok(Box::new(move || {
                    let directory = directory.map(|base| (base, fetch));
                    Ok(Box::new(Radio::new(stations, directory)) as Box<dyn Source>)
                }))
            }
            "podcasts" => {
                let jukelet_plugin_podcasts::Configured { feeds, every } =
                    jukelet_plugin_podcasts::SettingsDocument::read(settings)?;
                let counted = requests.clone();
                let fetch: jukelet_plugin_podcasts::Fetch =
                    std::sync::Arc::new(move |url: &str| counted.fetch_feed(url));
                Ok(Box::new(move || {
                    Ok(Box::new(Podcasts::new(feeds, fetch, every)) as Box<dyn Source>)
                }))
            }
            "local-files" => {
                let root = jukelet_plugin_local_files::SettingsDocument::read(settings)?;
                Ok(Box::new(move || {
                    Ok(Box::new(LocalFiles::new(&root)) as Box<dyn Source>)
                }))
            }
            _ => Err("this program has no such source plugin".into()),
        }
    }
}

impl Linked {
    /// What makes the source of an instance: `spotify`, which has the accounts of its instance and keeps their
    /// sign-ins under its key ([`Linked::spotify`]), or one of the sources that are made of their settings alone.
    fn source_maker(
        &self,
        #[cfg_attr(not(feature = "spotify"), expect(unused_variables))] key: &ConfigKey,
        instance: &SourceInstance,
        requests: &jukelet_host::http::Requests,
    ) -> Result<Maker<dyn Source>, String> {
        match instance.plugin.as_str() {
            #[cfg(feature = "spotify")]
            "spotify" => self.spotify(key, instance, requests),
            _ => self.counted_source(&instance.plugin, &instance.settings, requests),
        }
    }
}

/// The output and surface plugins this program links, with how the devices of each are found while the configuration
/// has no instance of it. A search opens no device and sends none a command: the Sonos speakers are searched for and
/// asked their names and groups ([`jukelet_plugin_sonos::look`]), the Stream Decks read from the system's list of
/// attached devices ([`jukelet_plugin_streamdeck::hid::attached`]), and the node's own sound device from the system's
/// default. The others have devices only through their settings or an account.
fn findable() -> Vec<Findable> {
    let plugin = |kind, name: &str, finding| Findable {
        kind,
        plugin: name
            .parse()
            .expect("the names of the linked plugins are slugs"),
        finding,
    };
    let search =
        |search: fn() -> Result<Vec<FoundDevice>, String>| Finding::Search(Arc::new(search));
    let not = |reason: &str| Finding::Not(reason.to_owned());
    let mut plugins = vec![
        plugin(
            DeviceKind::Output,
            "local-output",
            search(|| Ok(local_device(jukelet_plugin_local_output::default_device()))),
        ),
        plugin(
            DeviceKind::Output,
            "simulated-output",
            not("its one device, a browser's tab, comes with an instance"),
        ),
        plugin(
            DeviceKind::Output,
            "sonos",
            search(|| {
                jukelet_plugin_sonos::look(&jukelet_plugin_sonos::worker::Lan).map(speakers_found)
            }),
        ),
        plugin(
            DeviceKind::Surface,
            "streamdeck",
            search(|| jukelet_plugin_streamdeck::hid::attached().map(decks_found)),
        ),
        plugin(
            DeviceKind::Surface,
            "virtual-surface",
            not("its device is made by its settings: its keys, their size and its name"),
        ),
    ];
    if cfg!(feature = "spotify") {
        plugins.push(plugin(
            DeviceKind::Output,
            "spotify-connect",
            not("its devices are those the accounts of a Spotify source see, once it names the source"),
        ));
    }
    plugins
}

/// The node's own sound device, as an instance of `local-output` names it, if the machine has one.
fn local_device(system: Option<String>) -> Vec<FoundDevice> {
    (system.into_iter())
        .map(|system| FoundDevice {
            id: jukelet_plugin_local_output::DEVICE.to_owned(),
            name: jukelet_plugin_local_output::DEVICE_NAME.to_owned(),
            model: Some(system).filter(|system| !system.is_empty()),
        })
        .collect()
}

/// The speakers a search found, as an instance of `sonos` names them.
fn speakers_found(
    speakers: Vec<(String, jukelet_plugin_sonos::speaker::Description)>,
) -> Vec<FoundDevice> {
    (speakers.into_iter())
        .map(|(id, description)| FoundDevice {
            id,
            name: description.room,
            model: Some(description.model).filter(|model| !model.is_empty()),
        })
        .collect()
}

/// The decks the system lists, as an instance of `streamdeck` names them: by their serial numbers. A deck whose
/// serial number the system does not list is named by its model as a word, as its instance names it only once it
/// opened it.
fn decks_found(decks: Vec<jukelet_plugin_streamdeck::Attached>) -> Vec<FoundDevice> {
    (decks.into_iter())
        .map(|deck| {
            let model = deck.model.name();
            FoundDevice {
                id: (deck.serial).unwrap_or_else(|| jukelet_plugin_api::naming::device_word(model)),
                name: model.to_owned(),
                model: Some(model.to_owned()),
            }
        })
        .collect()
}

impl Plugins for Linked {
    fn findable(&self) -> Vec<Findable> {
        findable()
    }

    /// The schema each linked plugin declares for its settings, the file of its crate.
    fn declared_settings(&self) -> Vec<Declared> {
        declared_settings()
    }

    /// The source of an instance ([`Linked::source_maker`]), made in place.
    fn source_of(
        &self,
        key: &ConfigKey,
        instance: &SourceInstance,
        requests: &jukelet_host::http::Requests,
    ) -> Result<Box<dyn Source>, String> {
        (self.source_maker(key, instance, requests)?)()
    }

    /// The source of an instance, on a thread of its own.
    fn fused_source(
        &self,
        key: &ConfigKey,
        instance: &SourceInstance,
        requests: &jukelet_host::http::Requests,
        fuse: &Fuse,
    ) -> Result<Box<dyn Source>, String> {
        let make = self.source_maker(key, instance, requests)?;
        Ok(Box::new(Apart::make(fuse, make)?))
    }

    /// A source made without its key in the configuration, in place: its requests are counted where nothing reads
    /// them.
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        (self.counted_source(plugin, settings, &jukelet_host::http::Requests::default())?)()
    }

    /// `simulated-output`: one device, `browser`, that takes any HTTP stream in an encoding that current browsers
    /// play, as a browser tab does. Its volume is the browser's, not the node's. With the setting `speed` (1 to 1000)
    /// its position moves while it plays, that many times as fast as real time, for tests of the program that need
    /// progress (row B2 of `plan-0.2.md`); without it the position stays where it started. `sonos`, with the
    /// optional setting `hosts: [<address>, …]` for speakers that a search on this network does not find: every
    /// Sonos speaker, each named by its room as a word (ADR 0029); its optional setting `spotify: false` says that
    /// the household's speakers have no Spotify service, so that none of them says it plays the service's items.
    /// `local-output`, with the optional setting `volume` (0 to 100 per cent, 30 without it): one device, `speaker`,
    /// the machine's default sound device, playing local files and plain HTTP streams (ADR 0030).
    /// `spotify-connect`, with the setting `source`, the key of a source `spotify`: the Spotify Connect devices that
    /// the source's signed-in accounts see, each named by its name as a word, which play the service's items with
    /// the account of whoever listens (row D3 of `plan-0.4.md`).
    ///
    /// Made as [`fused_output`](Self::fused_output) makes it, on a thread of its own, but with a fuse that nobody
    /// watches: the node calls only `fused_output`, and the tests call this. An instance made here that panics or
    /// does not answer in time is refused every later call, and nothing says why.
    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        self.fused_output(plugin, settings, host, &Fuse::default())
    }

    /// Each on a thread of its own. The program polls the outputs `local-output`, `sonos`, `spotify-connect` and
    /// `simulated-output` there.
    fn fused_output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Output>, String> {
        match plugin.as_str() {
            "local-output" => {
                let volume = jukelet_plugin_local_output::SettingsDocument::read(settings)?.volume;
                let sound =
                    Apart::make(fuse, move || Ok(Box::new(LocalOutput::new(volume, host))))?;
                self.sound.borrow_mut().push(sound.hand());
                Ok(Box::new(sound))
            }
            "sonos" => {
                let jukelet_plugin_sonos::SettingsDocument { hosts, spotify } =
                    jukelet_plugin_sonos::SettingsDocument::read(settings)?;
                let detailed = crate::log::detailed();
                let speakers = Apart::make(fuse, move || {
                    let mut speakers = Sonos::new(hosts, host);
                    if !spotify {
                        speakers = speakers.without_spotify();
                    }
                    speakers.log_in_detail(detailed);
                    Ok(Box::new(speakers))
                })?;
                self.speakers.borrow_mut().push(speakers.hand());
                Ok(Box::new(speakers))
            }
            #[cfg(not(feature = "spotify"))]
            "spotify-connect" => Err(NO_SPOTIFY.into()),
            #[cfg(feature = "spotify")]
            "spotify-connect" => {
                let source = connect_settings(settings)?;
                let detailed = crate::log::detailed();
                let connect = Apart::make(fuse, move || {
                    let mut connect = Connect::new(host);
                    connect.log_in_detail(detailed);
                    Ok(Box::new(connect))
                })?;
                (self.connects.borrow_mut()).push(ConnectOf {
                    connect: connect.hand(),
                    source,
                    said: None,
                });
                Ok(Box::new(connect))
            }
            "simulated-output" => {
                let words = |list: &[&str]| list.iter().map(|word| String::from(*word)).collect();
                let accepts = AcceptedForms {
                    http_schemes: vec!["http".into(), "https".into()],
                    containers: words(&["adts", "flac", "mp3", "mp4", "ogg", "wav"]),
                    codecs: words(&["aac", "flac", "mp3", "opus", "pcm", "vorbis"]),
                    ..AcceptedForms::default()
                };
                let device = OutputDevice {
                    id: SIMULATED_DEVICE.into(),
                    name: "Browser".into(),
                    accepts,
                    volume: false,
                    // A clip plays as any request; the browser has no second channel.
                    announce: AnnounceStrategies {
                        pause_resume: true,
                        when_silent: true,
                        ..AnnounceStrategies::default()
                    },
                    // The browser is the only device, with nothing to group with.
                    grouping: false,
                    coordinator: None,
                };
                let speed = SimulatedOutputSettings::read(settings)?.speed;
                let clock = speed.map(|speed| Clock::new(speed.into()));
                let output = Apart::make(fuse, move || {
                    Ok(Box::new(SimulatedOutput::new(vec![device], host)))
                })?;
                (self.simulated.borrow_mut()).push((output.hand(), clock));
                Ok(Box::new(output))
            }
            _ => Err("this program has no such output plugin".into()),
        }
    }

    /// `virtual-surface` with `settings: { rows, columns, size, id }`: one device with that key grid and square keys
    /// of `size` pixels, named `id`, or `deck` without it, so that two of a node can be told apart. `streamdeck`,
    /// without settings: every Stream Deck attached to this machine, each named by its serial number in lower case.
    ///
    /// Made as [`fused_surface`](Self::fused_surface) makes it, on a thread of its own, but with a fuse that nobody
    /// watches: the node calls only `fused_surface`, and the tests call this. An instance made here that panics or
    /// does not answer in time is refused every later call, and nothing says why.
    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        self.fused_surface(plugin, settings, host, &Fuse::default())
    }

    /// Each on a thread of its own. The program polls the surface `streamdeck` there.
    fn fused_surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Surface>, String> {
        match plugin.as_str() {
            "virtual-surface" => {
                let written = VirtualSurfaceSettings::read(settings, LARGEST_KEY)?;
                let keys = KeyGrid {
                    rows: written.rows,
                    columns: written.columns,
                    image_width: written.size,
                    image_height: written.size,
                };
                let id = match written.id {
                    None => "deck".to_owned(),
                    Some(id) => match id.parse::<Slug>() {
                        Ok(id) => id.to_string(),
                        Err(_) => {
                            return Err(format!(
                                "'id' is a name of lower-case letters, digits and hyphens, as 'kitchen-deck'; \
                                 found '{id}'"
                            ));
                        }
                    },
                };
                let device = SurfaceDevice {
                    id,
                    name: "Virtual deck".into(),
                    keys,
                };
                let surface = Apart::make(fuse, move || {
                    Ok(Box::new(VirtualSurface::new(vec![device], host)))
                })?;
                Ok(Box::new(surface))
            }
            // One instance has every deck of the machine. A second would open the same devices again, and
            // where the system allows that, every key would be pressed twice.
            "streamdeck" if !alive(&self.decks).is_empty() => Err(
                "'streamdeck' is every Stream Deck of this machine and can be a surface only once"
                    .into(),
            ),
            "streamdeck" => {
                jukelet_plugin_streamdeck::SettingsDocument::read(settings)?;
                // The decks are opened on the instance's thread, where they are used.
                let decks = Apart::make(fuse, move || {
                    let mut plugin = StreamDeck::new(System::new()?, host);
                    for line in plugin.take_log() {
                        crate::say(&line);
                    }
                    Ok(Box::new(plugin))
                })?;
                self.decks.borrow_mut().push(decks.hand());
                Ok(Box::new(decks))
            }
            _ => Err("this program has no such surface plugin".into()),
        }
    }

    /// The integrations `mqtt`, whose service is a broker of the household's, and `simulated-integration`, whose
    /// service is a test: it has no settings.
    ///
    /// Made as [`fused_integration`](Self::fused_integration) makes it, on a thread of its own, but with a fuse that
    /// nobody watches: the node calls only `fused_integration`, and the tests call this. An instance made here that
    /// panics or does not answer in time is refused every later call, and nothing says why.
    fn integration(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostApi>,
    ) -> Result<Box<dyn Integration>, String> {
        self.fused_integration(plugin, settings, host, &Fuse::default())
    }

    /// Each on a thread of its own.
    fn fused_integration(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostApi>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Integration>, String> {
        match plugin.as_str() {
            "simulated-integration" => {
                SimulatedIntegrationSettings::read(settings)?;
                let made =
                    Apart::make(fuse, move || Ok(Box::new(SimulatedIntegration::new(host))))?;
                Ok(Box::new(made))
            }
            // The client connects on a thread of its own, so a broker that cannot be reached keeps no one waiting:
            // the plugin publishes once it is connected, and the log says what became of the connection. It asks
            // the node nothing, so it is not handed the host.
            "mqtt" => {
                let settings = jukelet_plugin_mqtt::Settings::read(settings)?;
                let made = Apart::make(fuse, move || {
                    let client = jukelet_plugin_mqtt::Client::start(&settings)?;
                    let said = Said::new(client, settings.broker.to_string(), crate::say);
                    Ok(Box::new(Mqtt::new(said, settings.base.clone())))
                })?;
                Ok(Box::new(made))
            }
            _ => Err("this program has no such integration plugin".into()),
        }
    }
}

#[cfg(feature = "spotify")]
/// The key of the source whose accounts the Spotify Connect output plays with, from its settings.
fn connect_settings(settings: &Settings) -> Result<String, String> {
    let source = ConnectSettings::read(settings)?;
    source
        .parse::<ConfigKey>()
        .map_err(|_| format!("'source': '{source}' is no key"))?;
    Ok(source)
}

/// The plugins this program links, by the name a configuration calls them, each with the text of the JSON Schema it
/// declares for its settings.
fn settings_schemas() -> Vec<(&'static str, &'static str)> {
    use jukelet_plugin_simulators::settings as simulators;
    #[cfg_attr(not(feature = "spotify"), expect(unused_mut))]
    let mut schemas = vec![
        ("local-files", jukelet_plugin_local_files::SETTINGS_SCHEMA),
        ("radio", jukelet_plugin_radio::SETTINGS_SCHEMA),
        ("podcasts", jukelet_plugin_podcasts::SETTINGS_SCHEMA),
        ("local-output", jukelet_plugin_local_output::SETTINGS_SCHEMA),
        (
            "simulated-output",
            simulators::SIMULATED_OUTPUT_SETTINGS_SCHEMA,
        ),
        ("sonos", jukelet_plugin_sonos::SETTINGS_SCHEMA),
        (
            "virtual-surface",
            simulators::VIRTUAL_SURFACE_SETTINGS_SCHEMA,
        ),
        ("streamdeck", jukelet_plugin_streamdeck::SETTINGS_SCHEMA),
        ("mqtt", jukelet_plugin_mqtt::SETTINGS_SCHEMA),
        (
            "simulated-integration",
            simulators::SIMULATED_INTEGRATION_SETTINGS_SCHEMA,
        ),
    ];
    #[cfg(feature = "spotify")]
    schemas.extend([
        (
            "spotify",
            jukelet_plugin_spotify::settings::SOURCE_SETTINGS_SCHEMA,
        ),
        (
            "spotify-connect",
            jukelet_plugin_spotify::settings::CONNECT_SETTINGS_SCHEMA,
        ),
    ]);
    schemas
}

/// The schemas the linked plugins declare for their settings, read once.
fn declared_settings() -> Vec<Declared> {
    static DECLARED: std::sync::OnceLock<Vec<Declared>> = std::sync::OnceLock::new();
    (DECLARED.get_or_init(|| {
        (settings_schemas().into_iter())
            .map(|(plugin, text)| Declared {
                plugin: plugin.into(),
                // Each file is generated as JSON, and the plugin's test holds it to what it generates.
                schema: serde_json::from_str(text)
                    .expect("a plugin's schema of its settings is JSON"),
            })
            .collect()
    }))
    .clone()
}

/// The device of the simulated output, which is all it has.
const SIMULATED_DEVICE: &str = "browser";

/// How often a clock reports the position: every second of position, as outputs do while they play.
const CLOCK_REPORTS: u64 = 1_000;

/// The position of what a simulated output plays, moved by the real time while it plays and `speed` times as fast,
/// so that a test of the program sees progress written (`simulated-output` with `settings: { speed }`). It starts
/// where the request was asked to start, stands still while the request is paused or still starting, and ends with
/// the request. It reports the position every second of position, as outputs do while they play; a pause is not
/// reported with a position of its own, so the node keeps the last report, up to a second of position before the
/// pause. A simulated output without it does not move, as in demo mode.
struct Clock {
    speed: u64,
    /// The request, how far it had played when it last stopped moving, and since when it moves.
    request: Option<(u64, u64, Option<Instant>)>,
    reported: Option<Instant>,
}

impl Clock {
    fn new(speed: u64) -> Self {
        Self {
            speed,
            request: None,
            reported: None,
        }
    }

    fn tick(&mut self, output: &mut SimulatedOutput, now: Instant) {
        let Some((play, moving)) = output.current(SIMULATED_DEVICE) else {
            self.request = None;
            return;
        };
        let speed = self.speed;
        let played = |from: u64, since: Instant| {
            let real = u64::try_from(now.duration_since(since).as_millis()).unwrap_or(u64::MAX);
            from.saturating_add(real.saturating_mul(speed))
        };
        let request = match self.request {
            Some(request) if request.0 == play => request,
            _ => {
                let start = (output.taken(SIMULATED_DEVICE)).map_or(0, |taken| taken.start_ms);
                (play, start, None)
            }
        };
        let (play, from, since) = request;
        self.request = Some(match (moving, since) {
            (true, None) => (play, from, Some(now)),
            (false, Some(since)) => (play, played(from, since), None),
            _ => request,
        });
        let every = Duration::from_millis(CLOCK_REPORTS / speed).max(Duration::from_millis(1));
        if let (true, Some(since)) = (moving, since)
            && (self.reported).is_none_or(|reported| now.duration_since(reported) >= every)
        {
            self.reported = Some(now);
            output.report_position(SIMULATED_DEVICE, played(from, since), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_plugin_api::output::PlayRequest;
    use jukelet_plugin_api::types::{Encoding, LocalFile, PlayableForm};
    #[cfg(feature = "spotify")]
    use jukelet_plugin_spotify::sign_in::REDIRECT;
    use jukelet_sdk::{Recorder, Reported};

    fn output() -> (SimulatedOutput, Recorder) {
        let device = OutputDevice {
            id: SIMULATED_DEVICE.into(),
            name: "Browser".into(),
            accepts: AcceptedForms {
                local_files: true,
                ..AcceptedForms::default()
            },
            volume: false,
            announce: Default::default(),
            grouping: false,
            coordinator: None,
        };
        let host = Recorder::new();
        (
            SimulatedOutput::new(vec![device], Box::new(host.clone())),
            host,
        )
    }

    fn request(play: u64, start_ms: u64) -> PlayRequest {
        PlayRequest {
            play,
            form: PlayableForm::LocalFile(LocalFile {
                path: "/media/story.mp3".into(),
                encoding: Encoding::default(),
            }),
            title: "Story".into(),
            start_ms,
            account: None,
        }
    }

    /// An output the program ticks and a surface, with nothing placed.
    const TICKED: &str = r#"
schema: 1
outputs:
  browser: { plugin: simulated-output, settings: { speed: 1 } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 1, columns: 2, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: start }
screens:
  start: { name: Start, placements: {} }
"#;

    /// What the program does with an instance at each step goes through the hand it keeps on it, under the fuse the
    /// node made it with (F-PLG-4): a panic there fails the instance in the node, which lets it go, and the program
    /// calls it no more. Its step makes the instance anew once the node's wait is over.
    #[test]
    fn a_panic_in_a_step_of_the_program_fails_the_instance_in_the_node() {
        let config = jukelet_host::config::parse(TICKED, "home.yaml").expect("a valid document");
        let plugins = Rc::new(Linked::default());
        let mut node = Node::start(&config, &*plugins, None).expect("the node starts");
        let mut tick = Rc::clone(&plugins).ticker(None, Default::default(), None);
        tick(&mut node);
        let caller = jukelet_host::caller::Caller::local();
        let outputs = node.overview(&caller).unwrap().outputs;
        assert_eq!(outputs.len(), 1);
        let output = (plugins.simulated.borrow().first())
            .map(|(output, _)| output.clone())
            .expect("the program ticks the output");
        // As the output's tick would, were it to panic.
        assert_eq!(
            output.call("tick", |_| panic!("made to panic in tick")),
            None::<()>
        );
        node.pump();
        let line = "output 'browser' (plugin 'simulated-output') panicked in tick: made to panic in tick. It is \
                    made anew in 1 s; until then its devices count as gone";
        assert_eq!(node.take_log(), [line]);
        assert!(node.overview(&caller).unwrap().outputs.is_empty());
        tick(&mut node);
        assert!(
            plugins.simulated.borrow().is_empty(),
            "the node let the instance go, and the program forgot it"
        );

        node.advance(Duration::from_secs(1));
        tick(&mut node);
        node.pump();
        let made = "output 'browser' (plugin 'simulated-output') was made anew";
        assert_eq!(node.take_log(), [made]);
        assert_eq!(node.overview(&caller).unwrap().outputs, outputs);
        assert_eq!(
            plugins.simulated.borrow().len(),
            1,
            "the program ticks the instance made anew"
        );
    }

    /// A source instance as a configuration document writes it.
    fn instance(written: serde_json::Value) -> SourceInstance {
        serde_json::from_value(written).expect("a source instance")
    }

    /// D181: the program tells the node every sign-in it keeps, and which is of another app than its source runs
    /// with; it forgets one when asked, and the source forgets the other app's when the account is signed out.
    #[cfg(feature = "spotify")]
    #[test]
    fn kept_sign_ins_that_nothing_uses_are_told_and_forgotten() {
        use jukelet_host::node::{KeptSignIn, KeptSignIns as _};
        let folder =
            std::env::temp_dir().join(format!("jukelet-kept-sign-ins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let plugins = Rc::new(Linked::keeping(Some(&folder)));
        let key: ConfigKey = "music".parse().unwrap();
        let app = "0123456789abcdef0123456789abcdef";
        let written = serde_json::json!({
            "plugin": "spotify",
            "settings": { "client-id": app },
            "accounts": { "family": {}, "kids": {} },
            "default-account": "family",
        });
        let mut source = plugins
            .source_of(&key, &instance(written), &Default::default())
            .unwrap();
        let now = seconds_now();
        let tokens = |app: &str| {
            jukelet_plugin_spotify::tokens::Kept {
                access: "made-up-access".into(),
                access_until: now + 3600,
                refresh: "made-up-refresh".into(),
                signed_in: now,
                scope: String::new(),
                day_unsure: false,
                app: Some(app.into()),
            }
            .to_text()
        };
        let sign_ins = SignIns::in_folder(&folder);
        // The family's, which is used; the kids', made with another app; that of an account the configuration
        // no longer has; and that of a source it no longer has.
        sign_ins.save("music", "family", &tokens(app)).unwrap();
        (sign_ins.save("music", "kids", &tokens("fedcba9876543210fedcba9876543210"))).unwrap();
        sign_ins.save("music", "guests", &tokens(app)).unwrap();
        sign_ins.save("songs", "family", &tokens(app)).unwrap();
        let kept = |source: &str, account: &str, of_another_app| KeptSignIn {
            source: source.into(),
            account: account.into(),
            of_another_app,
        };
        let view = SignInsKept(plugins.clone());
        assert_eq!(
            view.kept(),
            Ok(vec![
                kept("music", "family", false),
                kept("music", "guests", false),
                kept("music", "kids", true),
                kept("songs", "family", false),
            ])
        );
        let said = source.accounts().unwrap();
        assert!(said[0].authorised && !said[1].authorised);

        assert_eq!(view.forget("songs", "family"), Ok(true));
        assert_eq!(view.forget("songs", "family"), Ok(false));
        assert_eq!(view.forget("music", "guests"), Ok(true));
        // Signing the account out has its source forget the other app's tokens, kept under the account's key.
        assert_eq!(source.end_auth("kids".into()), Ok(()));
        assert_eq!(view.kept(), Ok(vec![kept("music", "family", false)]));
        assert!(source.accounts().unwrap()[0].authorised);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The requests a source sends through the node's client are counted in the count the node made for it (D172):
    /// a feed asked for at an address of this machine, which the client refuses before it connects, is counted as
    /// asked all the same. A source made without a count of the node's keeps a count that nothing reads.
    #[test]
    fn the_requests_of_a_source_are_counted_for_its_instance() {
        let plugins = Linked::default();
        let key: ConfigKey = "pods".parse().unwrap();
        let written = serde_json::json!({
            "plugin": "podcasts",
            "settings": { "feeds": [{ "key": "stories", "url": "https://127.0.0.1:9/feed.xml" }] },
        });
        let requests = jukelet_host::http::Requests::default();
        let mut source = plugins
            .source_of(&key, &instance(written), &requests)
            .unwrap();
        assert_eq!(requests.made(), 0, "nothing is asked before the source is");
        for _ in 0..500 {
            let _ = source.roots(None);
            let _ = source.get("feed/stories".into(), None);
            if requests.made() > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(requests.made(), 1, "the feed was asked for once");
    }

    #[cfg(feature = "spotify")]
    #[test]
    fn the_spotify_source_has_the_accounts_of_the_configuration_and_their_kept_sign_ins() {
        use jukelet_plugin_api::source::{AccountState, AuthError};
        let folder = std::env::temp_dir().join(format!("jukelet-spotify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let plugins = Linked::keeping(Some(&folder));
        let key: ConfigKey = "music".parse().unwrap();
        let written = serde_json::json!({
            "plugin": "spotify",
            "settings": { "client-id": "0123456789abcdef0123456789abcdef" },
            "accounts": { "family": { "label": "Family" }, "kids": {} },
            "default-account": "family",
        });
        let mut source = plugins
            .source_of(&key, &instance(written.clone()), &Default::default())
            .unwrap();
        let state = |account: &str, authorised| AccountState {
            account: account.into(),
            authorised,
            expires_at: None,
            not_kept: None,
            expires_unknown: None,
        };
        assert_eq!(
            source.accounts(),
            Ok(vec![state("family", false), state("kids", false)])
        );
        // A sign-in is kept in the identity data of the state folder under the instance's key, and read from
        // there: the source says the account is signed in without asking the service.
        let signed_in = seconds_now();
        let kept = jukelet_plugin_spotify::tokens::Kept {
            access: "made-up-access".into(),
            access_until: signed_in + 3600,
            refresh: "made-up-refresh".into(),
            signed_in,
            scope: String::new(),
            day_unsure: false,
            app: None,
        };
        let kids = AccountState {
            expires_at: Some(signed_in + jukelet_plugin_spotify::tokens::SIGN_IN_HOLDS),
            ..state("kids", true)
        };
        (SignIns::in_folder(&folder).save("music", "kids", &kept.to_text())).unwrap();
        assert_eq!(
            source.accounts(),
            Ok(vec![state("family", false), kids.clone()])
        );
        let identity = jukelet_host::identity::Identity::open(&folder).unwrap();
        assert!(identity.sign_in("music", "kids").is_some());
        // The same instance in another program, as after a restart, finds it.
        let mut again = (Linked::keeping(Some(&folder)).source_of(
            &key,
            &instance(written.clone()),
            &Default::default(),
        ))
        .unwrap();
        assert_eq!(again.accounts().unwrap()[1], kids);
        // A sign-in is begun at the service's address, with random bytes of the system's for its proof key and the
        // state the host gives.
        let begun = again
            .begin_auth("family".into(), "made-up-1".into())
            .unwrap();
        assert!(
            begun
                .open
                .starts_with("https://accounts.spotify.com/authorize?")
        );
        assert!(begun.open.contains("&state=made-up-1&"), "{}", begun.open);
        let other = again
            .begin_auth("family".into(), "made-up-1".into())
            .unwrap();
        assert_ne!(other.open, begun.open);
        let _ = std::fs::remove_dir_all(&folder);

        // The source is made again when its accounts change in the configuration. An account that stays is the
        // same account to both: a sign-in begun with the earlier source is finished with the later one, and one
        // begun with the later takes the place of it for the earlier, which may still be answering.
        let plugins = Linked::keeping(Some(&folder));
        let mut before = plugins
            .source_of(&key, &instance(written.clone()), &Default::default())
            .unwrap();
        let begun = before
            .begin_auth("family".into(), "made-up-2".into())
            .unwrap();
        let mut more = written.clone();
        more["accounts"]["guests"] = serde_json::json!({});
        let mut after = plugins
            .source_of(&key, &instance(more), &Default::default())
            .unwrap();
        assert_eq!(after.accounts().unwrap().len(), 3);
        let nonce = (begun.open.split_once("state=").unwrap().1)
            .split('&')
            .next()
            .unwrap();
        let other_state = format!("{REDIRECT}?code=made-up&state=x{nonce}");
        assert!(matches!(
            after.continue_auth("family".into(), other_state.clone()),
            Err(AuthError::NotTheAnswer(_))
        ));
        after
            .begin_auth("family".into(), "made-up-3".into())
            .unwrap();
        let denied = format!("{REDIRECT}?error=access_denied&state={nonce}");
        assert!(matches!(
            before.continue_auth("family".into(), denied),
            Err(AuthError::NotTheAnswer(_))
        ));
        // Signed out with one, the account is signed out for the other; an account the configuration no longer
        // names, or one of another app, is not the account it was.
        (SignIns::in_folder(&folder).save("music", "kids", &kept.to_text())).unwrap();
        assert!(before.accounts().unwrap()[1].authorised);
        assert_eq!(after.end_auth("kids".into()), Ok(()));
        assert!(!before.accounts().unwrap()[1].authorised);
        let mut other_app = written.clone();
        other_app["settings"]["client-id"] = "fedcba9876543210fedcba9876543210".into();
        let mut other = plugins
            .source_of(&key, &instance(other_app), &Default::default())
            .unwrap();
        assert_eq!(
            other.continue_auth("family".into(), other_state),
            Err(AuthError::NotBegun)
        );
        // A source the configuration no longer has, or has with another plugin, leaves no account behind: written
        // again under its key, it starts anew, and a sign-in begun before is not its own.
        let again = instance(written.clone());
        let mut source = plugins
            .source_of(&key, &again, &Default::default())
            .unwrap();
        source
            .begin_auth("family".into(), "made-up-4".into())
            .unwrap();
        plugins.forget_accounts_but_of([(&key, &again)].into_iter());
        let brought = format!("{REDIRECT}?code=made-up&state=x");
        let mut same = plugins
            .source_of(&key, &again, &Default::default())
            .unwrap();
        assert!(matches!(
            same.continue_auth("family".into(), brought.clone()),
            Err(AuthError::NotTheAnswer(_))
        ));
        let renamed: ConfigKey = "songs".parse().unwrap();
        plugins.forget_accounts_but_of([(&renamed, &again)].into_iter());
        assert!(plugins.spotify_accounts.borrow().is_empty());
        let radio = instance(serde_json::json!({ "plugin": "radio" }));
        plugins
            .source_of(&key, &again, &Default::default())
            .unwrap();
        plugins.forget_accounts_but_of([(&key, &radio)].into_iter());
        assert!(plugins.spotify_accounts.borrow().is_empty());
        let mut anew = plugins
            .source_of(&key, &again, &Default::default())
            .unwrap();
        assert_eq!(
            anew.continue_auth("family".into(), brought),
            Err(AuthError::NotBegun)
        );
        let _ = std::fs::remove_dir_all(&folder);

        // A node without a state folder keeps a sign-in in its memory, and says of every account that is signed
        // in that its sign-in ends with the node: saving it there never fails, so nothing else would say so.
        let passing = Linked::default();
        let mut source = passing
            .source_of(&key, &instance(written.clone()), &Default::default())
            .unwrap();
        (passing.sign_ins.save("music", "kids", &kept.to_text())).unwrap();
        let said = source.accounts().unwrap();
        assert_eq!(said[0], state("family", false));
        assert!(said[1].authorised);
        let why = said[1].not_kept.as_deref().expect("why it is not kept");
        assert!(
            why.contains("no state folder") && why.contains("--state"),
            "{why}"
        );

        // What the configuration must say, in words for who wrote it.
        let refused = |written: serde_json::Value| {
            (plugins
                .source_of(&key, &instance(written), &Default::default())
                .err())
            .expect("a refusal")
        };
        let app = serde_json::json!({ "client-id": "0123456789abcdef0123456789abcdef" });
        let said =
            refused(serde_json::json!({ "plugin": "spotify", "accounts": { "family": {} } }));
        assert!(said.contains("'client-id' is missing"), "{said}");
        let said = refused(serde_json::json!({ "plugin": "spotify", "settings": app }));
        assert!(said.contains("no accounts"), "{said}");
        let said = refused(serde_json::json!({
            "plugin": "spotify", "accounts": { "family": {} },
            "settings": { "client-id": "0123456789abcdef", "client-secret": "made-up" },
        }));
        assert!(said.contains("unknown field `client-secret`"), "{said}");
        let said = refused(serde_json::json!({
            "plugin": "spotify", "accounts": { "family": {} },
            "settings": { "client-id": "0123456789abcdef", "redirect": "http://example.org/" },
        }));
        assert!(said.contains("redirect address"), "{said}");
        let said = refused(serde_json::json!({
            "plugin": "spotify", "accounts": { "family": {} },
            "settings": { "client-id": "0123456789abcdef", "audiobooks": "yes" },
        }));
        assert!(said.contains("'audiobooks': invalid type"), "{said}");
    }

    /// One wake-up of the program at `ms` after `zero`, as `Linked::ticker` makes it.
    fn wake(output: &mut SimulatedOutput, clock: &mut Clock, zero: Instant, ms: u64) {
        output.tick();
        clock.tick(output, zero + Duration::from_millis(ms));
    }

    /// The positions reported since the last call, with the request each is of.
    fn positions(host: &Recorder) -> Vec<(u64, u64)> {
        (host.take().into_iter())
            .filter_map(|reported| match reported {
                Reported::PositionChanged { play, position, .. } => {
                    Some((play, position.elapsed_ms))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_clock_moves_the_position_from_the_start_while_it_plays_and_reports_every_second_of_it() {
        let (mut output, host) = output();
        let mut clock = Clock::new(10);
        let zero = Instant::now();
        output
            .play(SIMULATED_DEVICE.into(), request(1, 5_000))
            .unwrap();
        // Starting: it does not move yet.
        wake(&mut output, &mut clock, zero, 0);
        assert_eq!(output.current(SIMULATED_DEVICE), Some((1, false)));
        // Playing from here; the simulator says where it starts.
        wake(&mut output, &mut clock, zero, 0);
        assert_eq!(output.current(SIMULATED_DEVICE), Some((1, true)));
        assert_eq!(positions(&host), [(1, 5_000)]);
        for ms in [50, 80, 120, 160] {
            wake(&mut output, &mut clock, zero, ms);
        }
        // 50 ms of real time is 500 ms of position; the next report waits for a second of position (100 ms).
        assert_eq!(positions(&host), [(1, 5_500), (1, 6_600)]);
    }

    #[test]
    fn a_clock_stands_still_while_paused_and_goes_on_from_there() {
        let (mut output, host) = output();
        let mut clock = Clock::new(10);
        let zero = Instant::now();
        output.play(SIMULATED_DEVICE.into(), request(1, 0)).unwrap();
        wake(&mut output, &mut clock, zero, 0);
        wake(&mut output, &mut clock, zero, 0);
        wake(&mut output, &mut clock, zero, 200);
        output.pause(SIMULATED_DEVICE.into()).unwrap();
        wake(&mut output, &mut clock, zero, 300);
        wake(&mut output, &mut clock, zero, 5_000);
        assert_eq!(
            positions(&host),
            [(1, 0), (1, 2_000)],
            "nothing while paused"
        );
        output.resume(SIMULATED_DEVICE.into()).unwrap();
        wake(&mut output, &mut clock, zero, 6_000);
        wake(&mut output, &mut clock, zero, 6_100);
        // Paused at the wake-up 300 ms in: 3 s of position, and 1 s more since it went on.
        assert_eq!(positions(&host), [(1, 4_000)]);
    }

    #[test]
    fn a_clock_starts_a_new_request_where_it_is_asked_to_and_ends_with_it() {
        let (mut output, host) = output();
        let mut clock = Clock::new(10);
        let zero = Instant::now();
        output.play(SIMULATED_DEVICE.into(), request(1, 0)).unwrap();
        wake(&mut output, &mut clock, zero, 0);
        wake(&mut output, &mut clock, zero, 0);
        wake(&mut output, &mut clock, zero, 500);
        output
            .play(SIMULATED_DEVICE.into(), request(2, 60_000))
            .unwrap();
        wake(&mut output, &mut clock, zero, 600);
        wake(&mut output, &mut clock, zero, 700);
        wake(&mut output, &mut clock, zero, 800);
        assert_eq!(
            positions(&host),
            [(1, 0), (1, 5_000), (2, 60_000), (2, 61_000)]
        );
        output.stop(SIMULATED_DEVICE.into()).unwrap();
        wake(&mut output, &mut clock, zero, 2_000);
        assert_eq!(output.current(SIMULATED_DEVICE), None);
        assert_eq!(positions(&host), [], "a stopped request does not move");
    }

    /// The Spotify Connect output names its source in its settings, and is handed that source's accounts in the
    /// order the source has them, with its clients; the accounts of a source the configuration no
    /// longer has are not handed over.
    #[cfg(feature = "spotify")]
    #[test]
    fn the_spotify_connect_output_plays_with_the_accounts_of_its_source() {
        let read = |written: serde_json::Value| {
            let serde_json::Value::Object(written) = written else {
                panic!("settings are an object");
            };
            connect_settings(&written)
        };
        assert_eq!(
            read(serde_json::json!({ "source": "music" })),
            Ok("music".into())
        );
        assert!(read(serde_json::json!({})).is_err());
        assert!(read(serde_json::json!({ "source": 1 })).is_err());
        assert!(read(serde_json::json!({ "source": "music", "account": "kids" })).is_err());

        let plugins = Linked::default();
        let key: ConfigKey = "music".parse().unwrap();
        let written = serde_json::json!({
            "plugin": "spotify",
            "settings": { "client-id": "0123456789abcdef0123456789abcdef" },
            "accounts": { "kids": {}, "family": {} },
            "default-account": "family",
        });
        let source = plugins
            .source_of(&key, &instance(written.clone()), &Default::default())
            .unwrap();
        let settings = |source: &str| {
            let serde_json::Value::Object(settings) = serde_json::json!({ "source": source })
            else {
                unreachable!("an object")
            };
            settings
        };
        let output = plugins.output(
            &"spotify-connect".parse().unwrap(),
            &settings("music"),
            Box::new(jukelet_sdk::Recorder::new()),
        );
        let output = output.expect("the output is made");
        let keys = |plugins: &Linked| -> Vec<String> {
            (plugins.accounts_of("music").into_iter())
                .map(|(key, _)| key)
                .collect()
        };
        assert_eq!(
            keys(&plugins),
            ["family", "kids"],
            "in the order of their keys"
        );
        assert!(plugins.accounts_of("radio").is_empty());

        // The output is handed the default account; a second output over the same source has no accounts.
        let second = plugins
            .output(
                &"spotify-connect".parse().unwrap(),
                &settings("music"),
                Box::new(jukelet_sdk::Recorder::new()),
            )
            .expect("the output is made");
        let handed: Vec<(Vec<String>, Option<String>)> = (plugins.handouts().into_iter())
            .map(|(_, accounts, default)| {
                let keys = accounts.into_iter().map(|(key, _)| key).collect();
                (keys, default)
            })
            .collect();
        assert_eq!(
            handed,
            [
                (vec!["family".into(), "kids".into()], Some("family".into())),
                (Vec::new(), Some("family".into())),
            ]
        );
        drop((output, second));
        assert!(plugins.handouts().is_empty());
        drop(source);

        // A source of one account that names no default: that account is the default.
        let only = serde_json::json!({
            "plugin": "spotify",
            "settings": { "client-id": "0123456789abcdef0123456789abcdef" },
            "accounts": { "kids": {} },
        });
        let source = plugins
            .source_of(&key, &instance(only), &Default::default())
            .unwrap();
        let output = plugins
            .output(
                &"spotify-connect".parse().unwrap(),
                &settings("music"),
                Box::new(jukelet_sdk::Recorder::new()),
            )
            .expect("the output is made");
        let defaults: Vec<Option<String>> = (plugins.handouts().into_iter())
            .map(|(_, _, default)| default)
            .collect();
        assert_eq!(defaults, [Some("kids".to_owned())]);
        drop(output);
        drop(source);
        let radio = instance(serde_json::json!({ "plugin": "radio" }));
        plugins.forget_accounts_but_of([(&key, &radio)].into_iter());
        assert_eq!(keys(&plugins), Vec::<String>::new());
    }

    /// The schema a node of this program answers: the settings of each linked plugin typed under an instance that
    /// names it, and free-form under another.
    fn answered() -> serde_json::Value {
        jukelet_host::config::schema::typed(&Linked::default().declared_settings())
    }

    /// A document with one instance of each kind: a source, an output, a station's surface and an integration.
    fn document(kind: &str, plugin: &str, settings: serde_json::Value) -> serde_json::Value {
        let instance = serde_json::json!({ "plugin": plugin, "settings": settings });
        match kind {
            "source" => serde_json::json!({ "schema": 1, "sources": { "a": instance } }),
            "output" => serde_json::json!({ "schema": 1, "outputs": { "a": instance } }),
            "surface" => serde_json::json!({
                "schema": 1,
                "stations": { "a": { "surfaces": [instance], "output": "a/b", "default-profile": "c" } },
            }),
            _ => serde_json::json!({ "schema": 1, "integrations": { "a": instance } }),
        }
    }

    /// What the program does with an instance's settings when it makes the instance: refuses them, or makes it.
    /// Only settings that are refused are made here, as a plugin whose settings are taken looks for its devices; they
    /// are refused before.
    fn refused(kind: &str, plugin: &str, settings: &serde_json::Value) -> Result<(), String> {
        let plugins = Linked::default();
        let slug: Slug = plugin.parse().unwrap();
        let serde_json::Value::Object(settings) = settings.clone() else {
            panic!("settings are a map");
        };
        let host = || Box::new(jukelet_sdk::Recorder::new());
        let made = match kind {
            "source" => {
                let written = serde_json::json!({ "plugin": plugin, "settings": settings });
                let key: ConfigKey = "a".parse().unwrap();
                let requests = jukelet_host::http::Requests::default();
                plugins
                    .source_of(&key, &instance(written), &requests)
                    .map(drop)
            }
            "output" => plugins.output(&slug, &settings, host()).map(drop),
            "surface" => plugins.surface(&slug, &settings, host()).map(drop),
            _ => {
                let asking = Box::new(jukelet_sdk::integration::Asking::new());
                plugins.integration(&slug, &settings, asking).map(drop)
            }
        };
        match made {
            Ok(()) => Err(format!("the program made {plugin} of {settings:?}")),
            Err(reason) => {
                assert!(!reason.contains("no such"), "{plugin}: {reason}");
                Ok(())
            }
        }
    }

    /// Every linked plugin's settings are typed in the schema a node answers: settings the plugin takes follow it,
    /// and a setting misspelt, which the program refuses when it makes the instance, it refuses too. The core's
    /// schema, which the file holds and `jukelet config schema` prints, takes the misspelt setting.
    #[test]
    fn the_schema_a_node_answers_refuses_a_setting_exactly_when_the_plugin_does() {
        #[cfg_attr(not(feature = "spotify"), expect(unused_mut))]
        let mut cases = vec![
            (
                "source",
                "local-files",
                serde_json::json!({ "roots": ["/srv/music"] }),
                "root",
            ),
            (
                "source",
                "radio",
                serde_json::json!({ "directory": false }),
                "directroy",
            ),
            (
                "source",
                "podcasts",
                serde_json::json!({ "feeds": [] }),
                "every-hour",
            ),
            (
                "output",
                "local-output",
                serde_json::json!({ "volume": 25 }),
                "volum",
            ),
            (
                "output",
                "simulated-output",
                serde_json::json!({ "speed": 2 }),
                "sped",
            ),
            (
                "output",
                "sonos",
                serde_json::json!({ "hosts": ["192.0.2.20"] }),
                "host",
            ),
            (
                "surface",
                "virtual-surface",
                serde_json::json!({ "rows": 2, "columns": 3, "size": 96 }),
                "colour",
            ),
            ("surface", "streamdeck", serde_json::json!({}), "brightness"),
            (
                "integration",
                "mqtt",
                serde_json::json!({ "broker": "mqtt://broker.example" }),
                "brokers",
            ),
            (
                "integration",
                "simulated-integration",
                serde_json::json!({}),
                "speed",
            ),
        ];
        #[cfg(feature = "spotify")]
        cases.extend([
            (
                "source",
                "spotify",
                serde_json::json!({ "client-id": "0123456789abcdef" }),
                "client-secret",
            ),
            (
                "output",
                "spotify-connect",
                serde_json::json!({ "source": "music" }),
                "sources",
            ),
        ]);
        let declared: Vec<String> = (settings_schemas().into_iter())
            .map(|(plugin, _)| plugin.to_owned())
            .collect();
        let mut tried: Vec<String> = cases
            .iter()
            .map(|(_, plugin, ..)| (*plugin).to_owned())
            .collect();
        tried.sort();
        let mut every = declared.clone();
        every.sort();
        assert_eq!(tried, every, "a case for every linked plugin");

        let typed = jukelet_sdk::settings::Judge::new(&answered());
        let core = jukelet_sdk::settings::Judge::new(jukelet_host::config::schema::whole());
        for (kind, plugin, taken, misspelt) in cases {
            assert_eq!(
                typed.judge(&document(kind, plugin, taken.clone())),
                Ok(()),
                "{plugin}"
            );
            let mut wrong = taken.clone();
            wrong[misspelt] = serde_json::json!(1);
            refused(kind, plugin, &wrong).unwrap();
            assert!(
                typed.judge(&document(kind, plugin, wrong.clone())).is_err(),
                "{plugin}: {wrong}"
            );
            assert_eq!(
                core.judge(&document(kind, plugin, wrong)),
                Ok(()),
                "{plugin}"
            );
        }

        // A plugin the program does not have is the node's to refuse; its settings stay free-form.
        let unknown = document("source", "cassettes", serde_json::json!({ "anything": 1 }));
        assert_eq!(typed.judge(&unknown), Ok(()));
        // Settings a plugin needs are refused when they are not written, as the program refuses them.
        let bare =
            serde_json::json!({ "schema": 1, "integrations": { "a": { "plugin": "mqtt" } } });
        assert!(typed.judge(&bare).is_err());
        let bare = serde_json::json!({ "schema": 1, "outputs": { "a": { "plugin": "sonos" } } });
        assert_eq!(typed.judge(&bare), Ok(()));
    }

    /// The documents the repository ships follow the schema a node answers, but one the migration tool writes for a
    /// household to finish, whose source `spotify` has no settings yet, which the program refuses too.
    #[test]
    fn the_shipped_documents_follow_the_schema_a_node_answers() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let judge = jukelet_sdk::settings::Judge::new(&answered());
        for (path, follows) in [
            ("crates/jukelet-host/src/config/defaults.yaml", true),
            ("crates/jukeletd/src/demo.yaml", true),
            (
                "tools/poc-migration/tests/fixtures/expected/household.yaml",
                true,
            ),
            (
                "tools/poc-migration/tests/fixtures/expected-spotify/household.yaml",
                cfg!(not(feature = "spotify")),
            ),
        ] {
            let text = std::fs::read_to_string(root.join(path)).unwrap();
            let options = serde_saphyr::options! { strict_booleans: true };
            let document: serde_json::Value =
                serde_saphyr::from_str_with_options(&text, options).unwrap();
            let judged = judge.judge(&document);
            match follows {
                true => assert_eq!(judged, Ok(()), "{path}"),
                false => {
                    let said = judged.unwrap_err();
                    assert!(said.contains("settings"), "{path}: {said}");
                }
            }
        }
    }

    /// The schema a node answers is the core's with each linked plugin's settings as a definition of its own, and its
    /// sections refer to nothing outside them.
    #[test]
    fn the_settings_of_each_plugin_are_a_definition_of_the_answer() {
        let answered = answered();
        for (plugin, text) in settings_schemas() {
            let declared: serde_json::Value = serde_json::from_str(text).unwrap();
            let defined = &answered["$defs"][format!("settings.{plugin}")];
            assert_eq!(defined["title"], declared["title"], "{plugin}");
        }
        let password = &answered["$defs"]["settings.mqtt"]["properties"]["password"];
        assert_eq!(password["writeOnly"], serde_json::json!(true));
        // The MCP bridge answers at most 100 kB.
        let size = serde_json::to_string(&answered).unwrap().len();
        assert!(size < 100_000, "{size}");
        for section in ["sources", "outputs", "stations", "integrations"] {
            let schema = jukelet_host::config::schema::section_of(&answered, section).unwrap();
            jukelet_sdk::settings::Judge::new(&schema);
            assert!(
                schema["$defs"].get("SettingsOfPlugins").is_some(),
                "{section}"
            );
        }
    }

    /// The settings of the Sonos output are read without making the plugin, which would look for speakers on the
    /// network: a household has the Spotify service unless `spotify` says no, and nothing but true or false says it.
    #[test]
    fn the_settings_of_the_sonos_output_say_whether_the_household_has_spotify() {
        use jukelet_plugin_sonos::SettingsDocument;
        let read = |written: serde_json::Value| {
            let serde_json::Value::Object(written) = written else {
                panic!("settings are an object");
            };
            SettingsDocument::read(&written)
        };
        assert_eq!(
            read(serde_json::json!({})),
            Ok(SettingsDocument {
                hosts: Vec::new(),
                spotify: true
            })
        );
        assert_eq!(
            read(serde_json::json!({ "spotify": false, "hosts": ["192.0.2.38"] })),
            Ok(SettingsDocument {
                hosts: vec!["192.0.2.38".into()],
                spotify: false
            })
        );
        assert_eq!(
            read(serde_json::json!({ "spotify": true })).map(|read| read.spotify),
            Ok(true)
        );
        for not in [
            serde_json::json!("no"),
            serde_json::json!(0),
            serde_json::Value::Null,
        ] {
            let said = read(serde_json::json!({ "spotify": not })).unwrap_err();
            assert!(said.starts_with("'spotify': invalid type"), "{not}: {said}");
        }
    }

    /// A build without the feature `spotify` (D168) refuses the source `spotify` and the output `spotify-connect`
    /// by name, so that a configuration that has them says why it cannot run.
    #[cfg(not(feature = "spotify"))]
    #[test]
    fn a_build_without_spotify_says_so_of_its_plugins() {
        let plugins = Linked::default();
        let key: ConfigKey = "music".parse().unwrap();
        let written = serde_json::json!({
            "plugin": "spotify", "accounts": { "family": {} },
            "settings": { "client-id": "0123456789abcdef" },
        });
        let requests = jukelet_host::http::Requests::default();
        let said = (plugins.source_of(&key, &instance(written), &requests))
            .err()
            .expect("no Spotify source");
        assert_eq!(said, NO_SPOTIFY);
        let settings: Settings =
            serde_json::from_value(serde_json::json!({ "source": "music" })).unwrap();
        let said = (plugins.output(
            &"spotify-connect".parse().unwrap(),
            &settings,
            Box::new(Recorder::new()),
        ))
        .err()
        .expect("no Spotify Connect output");
        assert_eq!(said, NO_SPOTIFY);
    }

    #[test]
    fn the_output_and_surface_plugins_say_how_their_devices_are_found() {
        let said: Vec<(DeviceKind, String, bool)> = (super::findable().into_iter())
            .map(|findable| {
                let searched = matches!(findable.finding, super::Finding::Search(_));
                (findable.kind, findable.plugin.to_string(), searched)
            })
            .collect();
        let mut expected = vec![
            (DeviceKind::Output, "local-output".to_owned(), true),
            (DeviceKind::Output, "simulated-output".to_owned(), false),
            (DeviceKind::Output, "sonos".to_owned(), true),
            (DeviceKind::Surface, "streamdeck".to_owned(), true),
            (DeviceKind::Surface, "virtual-surface".to_owned(), false),
        ];
        if cfg!(feature = "spotify") {
            expected.push((DeviceKind::Output, "spotify-connect".to_owned(), false));
        }
        assert_eq!(said, expected);
    }

    #[test]
    fn what_a_search_found_is_named_as_an_instance_names_it() {
        use jukelet_plugin_sonos::speaker::Description;
        use jukelet_plugin_streamdeck::Attached;
        let speaker = Description {
            udn: "RINCON_000000000000001400".into(),
            room: "Pokój Mii".into(),
            model: "SYMFONISK Bookshelf".into(),
        };
        assert_eq!(
            super::speakers_found(vec![("pokoj-mii".into(), speaker)]),
            [FoundDevice {
                id: "pokoj-mii".into(),
                name: "Pokój Mii".into(),
                model: Some("SYMFONISK Bookshelf".into()),
            }]
        );
        let decks = vec![
            Attached::of(0x008f, Some("AB12C3D4E5")).unwrap(),
            Attached::of(0x0080, None).unwrap(),
        ];
        let found: Vec<(String, String)> = (super::decks_found(decks).into_iter())
            .map(|deck| (deck.id, deck.name))
            .collect();
        assert_eq!(
            found,
            [
                ("ab12c3d4e5".to_owned(), "Stream Deck XL".to_owned()),
                ("stream-deck".to_owned(), "Stream Deck".to_owned())
            ]
        );
        assert_eq!(super::local_device(None), []);
        assert_eq!(
            super::local_device(Some("Made-up DAC".into())),
            [FoundDevice {
                id: "speaker".into(),
                name: "Audio output".into(),
                model: Some("Made-up DAC".into()),
            }]
        );
    }

    #[test]
    fn the_speed_of_a_simulated_output_is_a_whole_number_from_1_to_1000() {
        let linked = Linked::default();
        let plugin: Slug = "simulated-output".parse().unwrap();
        let with = |speed: serde_json::Value| {
            let settings = Settings::from_iter([("speed".to_owned(), speed)]);
            (linked.output(&plugin, &settings, Box::new(Recorder::new()))).map(|_| ())
        };
        assert_eq!(with(1.into()), Ok(()));
        assert_eq!(with(1000.into()), Ok(()));
        let refused = Err("'speed' is a whole number from 1 to 1000".to_owned());
        for speed in [0.into(), 1001.into(), 2.5.into(), "fast".into()] {
            assert_eq!(with(speed), refused);
        }
    }
}
