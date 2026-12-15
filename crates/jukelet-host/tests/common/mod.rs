//! What the tests of the node share: a small household, the simulators as this "program's" plugins, and a
//! started node with a hand on its devices.

#![allow(dead_code)]

use jukelet_core::Event;
use jukelet_core::config::Config;
use jukelet_domain::id::ConfigKey;
use jukelet_domain::id::{ItemId, Slug};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile};
use jukelet_host::config::parse;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_api::HostApi;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_api::output::{
    AcceptedForms, AnnounceStrategies, Clip, Device as Speaker, Output, Overlay, PlayRequest,
};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as Deck, Image, KeyGrid, Surface};
use jukelet_plugin_api::tree_provider::TreeProvider;
use jukelet_plugin_api::types::{Error, HttpStream, PlayableForm, ServiceUri};
use jukelet_plugin_simulators::{
    Accounts, Favourites, Node as Entry, SimulatedIntegration, SimulatedOutput, SimulatedSource,
    Throttle, VirtualSurface,
};
use jukelet_render::{FontSet, Profile, Theme, render};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

pub const HOUSEHOLD: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      radio: { order: 20, item: { source: catalogue, path: trojka }, label: "Radio" }
      album: { order: 30, item: { source: catalogue, path: album } }
      gone: { order: 40, item: { source: catalogue, path: deleted }, label: "Missing" }
"#;

pub fn stream(url: &str) -> PlayableForm {
    PlayableForm::HttpStream(HttpStream {
        url: url.into(),
        encoding: Default::default(),
        live: false,
    })
}

pub fn catalogue() -> SimulatedSource {
    let spotify = PlayableForm::ServiceUri(ServiceUri {
        service: "spotify".into(),
        uri: "spotify:album:1".into(),
    });
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![Entry::track(
                "sam/1",
                "Wielki pożar",
                stream("http://files/sam-1.mp3"),
            )],
        ),
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        ),
        Entry::track("album", "Kind of Blue", spotify),
    ])
}

/// The catalogue with a folder `many` of `many` tracks, `many/1` and on, for a test that needs many items.
pub fn catalogue_with_many(many: u64) -> SimulatedSource {
    let track = |n: u64| {
        let id = format!("many/{n}");
        Entry::track(&id, &id, stream(&format!("https://service.example/{id}")))
    };
    let entries = vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![Entry::track(
                "sam/1",
                "Wielki pożar",
                stream("http://files/sam-1.mp3"),
            )],
        ),
        Entry::folder("many", "Many", (1..=many).map(track).collect()),
    ];
    SimulatedSource::new(entries)
}

/// A plugin that the test keeps a hand on after the node has taken it.
pub struct Shared<T>(Rc<RefCell<T>>);

impl Output for Shared<SimulatedOutput> {
    fn devices(&mut self) -> Result<Vec<Speaker>, Error> {
        self.0.borrow_mut().devices()
    }
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.0.borrow_mut().play(device, request)
    }
    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().stop(device)
    }
    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().pause(device)
    }
    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().resume(device)
    }

    fn announce(&mut self, device: String, clip: Clip, strategy: Overlay) -> Result<(), Error> {
        self.0.borrow_mut().announce(device, clip, strategy)
    }
    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.0.borrow_mut().volume(device)
    }
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.0.borrow_mut().set_volume(device, percent)
    }
    fn join(&mut self, device: String, coordinator: String) -> Result<(), Error> {
        self.0.borrow_mut().join(device, coordinator)
    }
    fn leave(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().leave(device)
    }
}

impl Surface for Shared<VirtualSurface> {
    fn devices(&mut self) -> Result<Vec<Deck>, Error> {
        self.0.borrow_mut().devices()
    }
    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        self.0
            .borrow_mut()
            .set_key_image(device, row, column, image)
    }
    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().clear(device)
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.0.borrow_mut().set_brightness(device, percent)
    }
}

impl Integration for Shared<SimulatedIntegration> {
    fn changed(&mut self, event: String) {
        self.0.borrow_mut().changed(event)
    }
    fn answered(&mut self, request: u64, answer: Result<String, String>) {
        self.0.borrow_mut().answered(request, answer)
    }
    fn poll(&mut self) {
        self.0.borrow_mut().poll()
    }
}

/// An output whose device can refuse to play and can go away, as a speaker that is unplugged does, and that says
/// of its requests only what the test makes it say ([`FickleState::report`]).
pub struct Fickle {
    state: Rc<RefCell<FickleState>>,
}

#[derive(Default)]
pub struct FickleState {
    pub refuses: bool,
    /// Whether it answers a play `timeout`, as an output that paces its own requests does when it cannot take one
    /// now.
    pub busy: bool,
    pub unplugged: bool,
    /// Set by the test to make the plugin tell the host that its devices changed.
    pub announce: bool,
    /// The codecs its device declares it plays; none until a test says.
    pub codecs: Vec<String>,
    /// The requests it took, by number, and how often it was told to stop.
    pub played: Vec<u64>,
    pub stops: usize,
    host: Option<Box<dyn HostEvents>>,
}

impl FickleState {
    /// Makes the device declare these codecs and tell the host that its devices changed, as a speaker after an
    /// update of its software might.
    pub fn declare(&mut self, codecs: &[&str]) {
        self.codecs = codecs.iter().map(|codec| String::from(*codec)).collect();
        self.host
            .as_mut()
            .expect("the plugin was created")
            .devices_changed();
    }

    /// Makes the device report what someone else plays on it, as a speaker played from a service's app would.
    pub fn elsewhere(&mut self, title: Option<&str>) {
        let host = self.host.as_mut().expect("the plugin was created");
        let playing = title.map(|title| jukelet_plugin_api::output::Foreign {
            state: jukelet_plugin_api::output::Transport::Playing,
            metadata: jukelet_plugin_api::output::NowPlaying {
                title: Some(title.into()),
                ..Default::default()
            },
            position: None,
        });
        host.foreign_changed("tab".into(), playing);
    }

    /// Makes the device report the transport of a request, as a speaker's events would.
    pub fn report(&mut self, play: u64, state: jukelet_plugin_api::output::Transport) {
        let host = self.host.as_mut().expect("the plugin was created");
        host.transport_changed("tab".into(), play, state);
    }
}

impl Output for Fickle {
    fn devices(&mut self) -> Result<Vec<Speaker>, Error> {
        let accepts = AcceptedForms {
            http_schemes: vec!["http".into(), "https".into()],
            codecs: self.state.borrow().codecs.clone(),
            ..AcceptedForms::default()
        };
        let device = Speaker {
            id: "tab".into(),
            name: "Fickle".into(),
            accepts,
            volume: false,
            announce: Default::default(),
            grouping: false,
            coordinator: None,
        };
        Ok(if self.state.borrow().unplugged {
            vec![]
        } else {
            vec![device]
        })
    }
    fn play(&mut self, _: String, request: PlayRequest) -> Result<(), Error> {
        let mut state = self.state.borrow_mut();
        if std::mem::take(&mut state.announce) {
            state.host.as_mut().unwrap().devices_changed();
        }
        if state.refuses {
            Err(Error::Unreachable("no route to the speaker".into()))
        } else if state.busy {
            Err(Error::Timeout)
        } else {
            state.played.push(request.play);
            Ok(())
        }
    }
    fn stop(&mut self, _: String) -> Result<(), Error> {
        self.state.borrow_mut().stops += 1;
        Ok(())
    }
    fn pause(&mut self, _: String) -> Result<(), Error> {
        Err(Error::NotSupported)
    }
    fn resume(&mut self, _: String) -> Result<(), Error> {
        Err(Error::NotSupported)
    }
    fn volume(&mut self, _: String) -> Result<u8, Error> {
        Err(Error::NotSupported)
    }
    fn set_volume(&mut self, _: String, _: u8) -> Result<(), Error> {
        Err(Error::NotSupported)
    }
}

/// What a simulated source with `settings: { service: true }` offers: a streaming service that asks for a sign-in,
/// with the accounts of [`Simulators::accounts`]. Its identifiers are none of the catalogue's. Two of its tracks only
/// the account `kids` has, and its library holds a track for everyone, one of `kids`, with a cover, and one of
/// `family`. The third of its songs has a cover and may not be kept by a host. Its artist `band` has an album that
/// only `kids` has.
pub fn service() -> SimulatedSource {
    SimulatedSource::new(service_entries())
}

/// The entries with every form of a track in the place of an item of `service` named after the track.
fn by_service(entries: Vec<Entry>, service: &str) -> Vec<Entry> {
    (entries.into_iter())
        .map(|mut entry| {
            if !entry.forms.is_empty() {
                entry.forms = vec![PlayableForm::ServiceUri(ServiceUri {
                    service: service.into(),
                    uri: format!("{service}:track:{}", entry.id.replace('/', "-")),
                })];
            }
            entry.children = by_service(entry.children, service);
            entry
        })
        .collect()
}

fn service_entries() -> Vec<Entry> {
    vec![
        Entry::folder(
            "library",
            "Library",
            vec![
                Entry::track(
                    "library/anthem",
                    "Anthem",
                    stream("https://service.example/anthem"),
                ),
                Entry::track(
                    "library/lullaby",
                    "Lullaby",
                    stream("https://service.example/lullaby"),
                )
                .with_picture(cover())
                .only_for("kids"),
                Entry::track(
                    "library/news",
                    "News",
                    stream("https://service.example/news"),
                )
                .only_for("family"),
            ],
        ),
        Entry::folder(
            "songs",
            "Songs",
            vec![
                Entry::track("songs/1", "First song", stream("https://service.example/1")),
                Entry::track(
                    "songs/2",
                    "Second song",
                    stream("https://service.example/2"),
                ),
                Entry::track("songs/3", "Third song", stream("https://service.example/3"))
                    .with_picture(cover())
                    .kept_for(0),
            ],
        ),
        Entry::track("tune", "Tune", stream("https://service.example/tune")),
        // An artist with an album for everyone and one that only `kids` has.
        Entry::folder(
            "band",
            "Band",
            vec![
                Entry::folder(
                    "band/one",
                    "One",
                    vec![
                        Entry::track("band/one/1", "One 1", stream("https://service.example/o1")),
                        Entry::track("band/one/2", "One 2", stream("https://service.example/o2")),
                    ],
                ),
                Entry::folder(
                    "band/two",
                    "Two",
                    vec![Entry::track(
                        "band/two/1",
                        "Two 1",
                        stream("https://service.example/t1"),
                    )],
                )
                .only_for("kids"),
            ],
        )
        .with_kind(Some(jukelet_plugin_api::types::ItemKind::Artist)),
        Entry::track("rhyme", "Rhyme", stream("https://service.example/rhyme")).only_for("kids"),
        Entry::track("verse", "Verse", stream("https://service.example/verse")).only_for("kids"),
    ]
}

/// A small picture that a source hands over as a cover: 2 × 2 pixels of one colour, as a PNG file.
fn cover() -> jukelet_plugin_api::types::Picture {
    let mut file = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut file, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[200, 40, 60, 255].repeat(4))
            .unwrap();
        writer.finish().unwrap();
    }
    jukelet_plugin_api::types::Picture {
        media_type: "image/png".into(),
        bytes: file,
    }
}

/// The catalogue a source has from the next time it is asked, when the test set one.
pub type Changed = Rc<std::cell::Cell<Option<fn() -> SimulatedSource>>>;

/// What the test does when a source is asked for an item, with its path, before the source answers.
pub type OnGet = Rc<RefCell<Option<Box<dyn FnMut(&str)>>>>;

/// The catalogue as a service that can be out of reach, and that counts what it is asked.
struct Remote {
    catalogue: SimulatedSource,
    offline: Rc<std::cell::Cell<bool>>,
    asked: Rc<std::cell::Cell<usize>>,
    gotten: Rc<RefCell<Vec<String>>>,
    on_get: OnGet,
    changed: Changed,
    broken: Rc<std::cell::Cell<bool>>,
    waiting: Rc<std::cell::Cell<u32>>,
    describing: Rc<std::cell::Cell<u32>>,
    paged: Rc<std::cell::Cell<usize>>,
    entries_away: Rc<std::cell::Cell<bool>>,
    searching: Rc<std::cell::Cell<u32>>,
    short: Rc<std::cell::Cell<bool>>,
    unsearched: Rc<std::cell::Cell<bool>>,
    loose: Rc<std::cell::Cell<bool>>,
    calls: Rc<std::cell::Cell<usize>>,
    unanswered: Rc<std::cell::Cell<u32>>,
}

impl Remote {
    /// Counts a call of the source or of its tree.
    fn called(&self) {
        self.calls.set(self.calls.get() + 1);
    }

    fn reach(&mut self) -> Result<&mut SimulatedSource, Error> {
        if self.offline.get() {
            return Err(Error::Unreachable("the catalogue does not answer".into()));
        }
        if self.broken.get() {
            return Err(Error::Other("the catalogue cannot be read".into()));
        }
        if let Some(changed) = self.changed.take() {
            self.catalogue = changed();
        }
        Ok(&mut self.catalogue)
    }
}

impl Source for Remote {
    fn roots(
        &mut self,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<jukelet_plugin_api::types::Item>, Error> {
        self.called();
        Source::roots(self.reach()?, account)
    }
    fn get(
        &mut self,
        id: jukelet_plugin_api::types::ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::types::Item, Error> {
        self.called();
        self.asked.set(self.asked.get() + 1);
        self.gotten.borrow_mut().push(id.clone());
        if let Some(hook) = self.on_get.borrow_mut().as_mut() {
            hook(&id);
        }
        self.reach()?.get(id, account)
    }
    fn children(
        &mut self,
        id: jukelet_plugin_api::types::ExternalId,
        page: jukelet_plugin_api::types::Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, Error> {
        self.called();
        if self.waiting.get() > 0 {
            self.waiting.set(self.waiting.get() - 1);
            return Err(Error::Timeout);
        }
        self.reach()?.children(id, page, account)
    }
    fn forms(
        &mut self,
        id: jukelet_plugin_api::types::ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.called();
        if self.describing.get() > 0 {
            self.describing.set(self.describing.get() - 1);
            return Err(Error::Timeout);
        }
        self.reach()?.forms(id, account)
    }
    fn artwork(
        &mut self,
        id: jukelet_plugin_api::types::ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::types::Picture, Error> {
        self.called();
        self.reach()?.artwork(id, account)
    }
    fn search(
        &mut self,
        query: String,
        kinds: Vec<jukelet_plugin_api::types::ItemKind>,
        page: jukelet_plugin_api::types::Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, Error> {
        self.called();
        if self.unsearched.get() {
            return Err(Error::NotSupported);
        }
        if self.waiting.get() > 0 {
            self.waiting.set(self.waiting.get() - 1);
            return Err(Error::Timeout);
        }
        if self.loose.get() {
            let all = jukelet_plugin_api::types::Page {
                cursor: None,
                limit: u32::MAX,
            };
            return self.reach()?.search(query, Vec::new(), all, account);
        }
        self.reach()?.search(query, kinds, page, account)
    }
    fn set_favourite(
        &mut self,
        id: jukelet_plugin_api::types::ExternalId,
        favourite: bool,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<(), Error> {
        self.called();
        self.reach()?.set_favourite(id, favourite, account)
    }
    /// A source knows its accounts without asking its service.
    fn accounts(&mut self) -> Result<Vec<jukelet_plugin_api::source::AccountState>, Error> {
        self.called();
        self.catalogue.accounts()
    }
    fn redirect_address(&mut self) -> Result<Option<String>, Error> {
        self.catalogue.redirect_address()
    }
    /// A sign-in is the service's own page: the catalogue being out of reach says nothing of it.
    fn begin_auth(
        &mut self,
        account: String,
        state: String,
    ) -> Result<jukelet_plugin_api::source::AuthBegun, Error> {
        self.called();
        self.catalogue.begin_auth(account, state)
    }
    fn continue_auth(
        &mut self,
        account: String,
        input: String,
    ) -> Result<jukelet_plugin_api::source::SignedIn, jukelet_plugin_api::source::AuthError> {
        self.called();
        if self.unanswered.get() > 0 {
            self.unanswered.set(self.unanswered.get() - 1);
            return Err(jukelet_plugin_api::source::AuthError::Failed(
                Error::Unreachable("the service does not answer".into()),
            ));
        }
        self.catalogue.continue_auth(account, input)
    }
    fn end_auth(&mut self, account: String) -> Result<(), Error> {
        self.called();
        self.catalogue.end_auth(account)
    }
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}

/// The catalogue's tree, out of reach and slow to answer as the catalogue is.
impl TreeProvider for Remote {
    fn roots(
        &mut self,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<jukelet_plugin_api::tree_provider::Node>, Error> {
        self.called();
        TreeProvider::roots(self.reach()?, account)
    }
    fn child_nodes(
        &mut self,
        key: String,
        page: jukelet_plugin_api::types::Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::tree_provider::NodePage, Error> {
        self.called();
        self.paged.set(self.paged.get() + 1);
        if self.waiting.get() > 0 {
            self.waiting.set(self.waiting.get() - 1);
            return Err(Error::Timeout);
        }
        self.reach()?.child_nodes(key, page, account)
    }
    fn entries(
        &mut self,
        key: String,
        page: jukelet_plugin_api::types::Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, Error> {
        self.called();
        self.paged.set(self.paged.get() + 1);
        if self.entries_away.get() {
            return Err(Error::Unreachable("the entries do not come".into()));
        }
        let mut page = page;
        if self.short.get() {
            page.limit -= 1;
        }
        self.reach()?.entries(key, page, account)
    }
    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: jukelet_plugin_api::types::Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::types::ItemPage, Error> {
        self.called();
        self.paged.set(self.paged.get() + 1);
        if self.unsearched.get() {
            return Err(Error::NotSupported);
        }
        if page.cursor.is_some() && self.searching.get() > 0 {
            self.searching.set(self.searching.get() - 1);
            return Err(Error::Timeout);
        }
        self.reach()?.entries_by_prefix(key, prefix, page, account)
    }
}

/// The plugins this "program" was built with: the simulators. It remembers the instances it made.
#[derive(Default)]
pub struct Simulators {
    /// While set, every source of this program answers that it cannot be reached.
    pub offline: Rc<std::cell::Cell<bool>>,
    /// How many sources were created, and how often any of them was asked for an item.
    pub sources: std::cell::Cell<usize>,
    pub asked: Rc<std::cell::Cell<usize>>,
    /// The items the sources were asked for, by their paths, in the order they were asked.
    pub gotten: Rc<RefCell<Vec<String>>>,
    /// When set, called as a source is asked for an item, before it answers.
    pub on_get: OnGet,
    /// When set, the catalogue the source has from the next time it is asked, as a folder whose files changed.
    pub changed: Changed,
    /// While set, every source of this program fails to read its catalogue, as a folder it may not read.
    pub broken: Rc<std::cell::Cell<bool>>,
    /// How many more times the sources answer `timeout` when asked for the entries of a container, as a source that
    /// asks on a thread of its own does until its answer comes.
    pub waiting: Rc<std::cell::Cell<u32>>,
    /// How many more times the sources answer `timeout` when asked for the forms of an item, as a source that asks on
    /// a thread of its own does until its answer comes.
    pub describing: Rc<std::cell::Cell<u32>>,
    /// How many pages of child nodes and of entries the sources' trees were asked for.
    pub paged: Rc<std::cell::Cell<usize>>,
    /// While set, the trees list child nodes but not entries, as a directory whose categories the plugin has and
    /// whose stations come over the network.
    pub entries_away: Rc<std::cell::Cell<bool>>,
    /// How many more times the trees answer `timeout` when asked for a further page of what a prefix finds, as a
    /// directory that answers its first page from what it keeps and the rest over the network.
    pub searching: Rc<std::cell::Cell<u32>>,
    /// While set, the trees answer a page of entries one short of what is asked, as a provider whose pages are of a
    /// size of its own.
    pub short: Rc<std::cell::Cell<bool>>,
    /// While set, the sources and their trees answer that they do not search, as the local files do.
    pub unsearched: Rc<std::cell::Cell<bool>>,
    /// While set, a search of a source answers all it finds on one page, of every type, as a source that heeds
    /// neither the types nor the size of a page asked for.
    pub loose: Rc<std::cell::Cell<bool>>,
    /// How many calls the sources and their trees were made, of every kind.
    pub calls: Rc<std::cell::Cell<usize>>,
    /// How many more times the service of a source cannot be reached when what was brought back for a sign-in is
    /// handed on to it, so that the source answers `unreachable`.
    pub unanswered: Rc<std::cell::Cell<u32>>,
    /// The accounts of the sources with `settings: { service: true }`, for the test to sign in and to let run out.
    pub accounts: Accounts,
    /// The limit of the service behind every source of this program, for the test to set (D172 of `plan-0.4.md`).
    pub throttle: Throttle,
    /// The favourites marked at the accounts of the sources with `settings: { service: true }`.
    pub favourites: Favourites,
    /// The counts the node made for the sources of this program, by their keys: a test counts in one as a plugin
    /// does that sends a request through the node's client.
    pub requests: RefCell<BTreeMap<ConfigKey, jukelet_host::http::Requests>>,
    pub fickle: RefCell<Option<Rc<RefCell<FickleState>>>>,
    pub output: RefCell<Option<Rc<RefCell<SimulatedOutput>>>>,
    /// Every simulated output created, in order.
    pub outputs: RefCell<Vec<Rc<RefCell<SimulatedOutput>>>>,
    pub surface: RefCell<Option<Rc<RefCell<VirtualSurface>>>>,
    /// Every surface instance created, in order.
    pub surfaces: RefCell<Vec<Rc<RefCell<VirtualSurface>>>>,
    /// The integration `simulated-integration` created last.
    pub integration: RefCell<Option<Rc<RefCell<SimulatedIntegration>>>>,
    /// The output and surface plugins this program says it has, with how their devices are found (`node.devices`).
    pub findable: RefCell<Vec<jukelet_host::node::Findable>>,
    /// The speakers of the output `found-output`, each by its identifier and name, which an instance of it has.
    pub speakers: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
}

impl Plugins for Simulators {
    /// `simulated-source`, with `settings: { service: true }` for a service with accounts ([`service`]).
    fn source_of(
        &self,
        key: &ConfigKey,
        instance: &jukelet_host::config::SourceInstance,
        requests: &jukelet_host::http::Requests,
    ) -> Result<Box<dyn Source>, String> {
        (self.requests.borrow_mut()).insert(key.clone(), requests.clone());
        self.source(&instance.plugin, &instance.settings)
    }

    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            "simulated-source" => {
                self.sources.set(self.sources.get() + 1);
                let catalogue = match settings.get("service").and_then(|value| value.as_bool()) {
                    // `many: <n>` adds a folder `many` of n tracks, `many/1` and on, for a test that needs many items.
                    Some(true) => {
                        let many = settings.get("many").and_then(|value| value.as_u64());
                        let mut entries = service_entries();
                        if let Some(many) = many {
                            let track = |n: u64| {
                                let id = format!("many/{n}");
                                Entry::track(
                                    &id,
                                    &id,
                                    stream(&format!("https://service.example/{id}")),
                                )
                            };
                            entries.push(Entry::folder(
                                "many",
                                "Many",
                                (1..=many).map(track).collect(),
                            ));
                        }
                        // `by-service: <service>` makes its tracks items of that service, which only a client of the
                        // service plays, as a streaming service's are.
                        if let Some(by) =
                            settings.get("by-service").and_then(|value| value.as_str())
                        {
                            entries = by_service(entries, by);
                        }
                        SimulatedSource::new(entries)
                            .with_accounts(self.accounts.clone())
                            .with_favourites(self.favourites.clone())
                    }
                    // `many: <n>` without `service` adds the same folder to the catalogue.
                    _ => match settings.get("many").and_then(|value| value.as_u64()) {
                        Some(many) => catalogue_with_many(many),
                        None => catalogue(),
                    },
                }
                .with_throttle(self.throttle.clone());
                Ok(Box::new(Remote {
                    catalogue,
                    offline: self.offline.clone(),
                    asked: self.asked.clone(),
                    gotten: self.gotten.clone(),
                    on_get: self.on_get.clone(),
                    changed: self.changed.clone(),
                    broken: self.broken.clone(),
                    waiting: self.waiting.clone(),
                    describing: self.describing.clone(),
                    paged: self.paged.clone(),
                    entries_away: self.entries_away.clone(),
                    searching: self.searching.clone(),
                    short: self.short.clone(),
                    unsearched: self.unsearched.clone(),
                    loose: self.loose.clone(),
                    calls: self.calls.clone(),
                    unanswered: self.unanswered.clone(),
                }))
            }
            _ => Err("this program has no such source plugin".into()),
        }
    }

    /// `simulated-output`, with `settings: { volume: true }` for a device whose volume can be set, and
    /// `announce: [duck, …]` for the strategies of announcements it declares, `pause-resume` and `when-silent` if not
    /// said.
    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        if plugin.as_str() == "fickle-output" {
            let state = Rc::new(RefCell::new(FickleState {
                host: Some(host),
                ..FickleState::default()
            }));
            *self.fickle.borrow_mut() = Some(state.clone());
            return Ok(Box::new(Fickle { state }));
        }
        if plugin.as_str() == "found-output" {
            let speakers = (self.speakers.lock().unwrap().iter())
                .map(|(id, name)| Speaker {
                    id: id.clone(),
                    name: name.clone(),
                    accepts: AcceptedForms {
                        http_schemes: vec!["http".into()],
                        ..AcceptedForms::default()
                    },
                    volume: false,
                    announce: AnnounceStrategies::default(),
                    grouping: false,
                    coordinator: None,
                })
                .collect();
            let output = Rc::new(RefCell::new(SimulatedOutput::new(speakers, host)));
            self.outputs.borrow_mut().push(output.clone());
            return Ok(Box::new(Shared(output)));
        }
        if plugin.as_str() != "simulated-output" {
            return Err("this program has no such output plugin".into());
        }
        // A browser tab: it fetches anything over HTTP and has no client of any service. With `https: false` it
        // fetches plain HTTP only, as a network speaker that needs the stream proxy.
        let https = (settings.get("https")).is_none_or(|https| https.as_bool() != Some(false));
        let schemes = if https {
            vec!["http", "https"]
        } else {
            vec!["http"]
        };
        // With `plays: [mp3, …]`, the device names these containers and codecs, as a browser that says what it plays.
        let plays: Vec<String> = (settings.get("plays").and_then(|plays| plays.as_array()))
            .into_iter()
            .flatten()
            .filter_map(|word| word.as_str().map(String::from))
            .collect();
        // With `local-files: true`, the device plays files of the node itself, as a speaker the node drives does.
        let local_files =
            (settings.get("local-files")).is_some_and(|local| local.as_bool() == Some(true));
        // With `services: [spotify, …]`, the device has a client of each of these services, as a speaker with the
        // service's own software has.
        let services: Vec<String> = (settings.get("services"))
            .and_then(|services| services.as_array())
            .into_iter()
            .flatten()
            .filter_map(|word| word.as_str().map(String::from))
            .collect();
        // With `own-accounts: [spotify, …]`, the device plays these services with an account it holds itself, as a
        // network speaker to which its household added the service does (contract 0.15).
        let own_accounts: Vec<String> = (settings.get("own-accounts"))
            .and_then(|services| services.as_array())
            .into_iter()
            .flatten()
            .filter_map(|word| word.as_str().map(String::from))
            .collect();
        let accepts = AcceptedForms {
            services,
            http_schemes: schemes.into_iter().map(Into::into).collect(),
            local_files,
            containers: plays.clone(),
            codecs: plays,
            own_accounts,
        };
        let device = Speaker {
            id: "tab".into(),
            name: "Browser tab".into(),
            accepts,
            volume: (settings.get("volume")).is_some_and(|volume| volume.as_bool() == Some(true)),
            announce: match settings.get("announce").and_then(|list| list.as_array()) {
                Some(list) => {
                    let has = |word: &str| list.iter().any(|said| said.as_str() == Some(word));
                    AnnounceStrategies {
                        native_overlay: has("native-overlay"),
                        duck: has("duck"),
                        pause_resume: has("pause-resume"),
                        when_silent: has("when-silent"),
                    }
                }
                None => AnnounceStrategies {
                    pause_resume: true,
                    when_silent: true,
                    ..AnnounceStrategies::default()
                },
            },
            grouping: false,
            coordinator: None,
        };
        let output = Rc::new(RefCell::new(SimulatedOutput::new(vec![device], host)));
        *self.output.borrow_mut() = Some(output.clone());
        self.outputs.borrow_mut().push(output.clone());
        Ok(Box::new(Shared(output)))
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        if plugin.as_str() != "virtual-surface" {
            return Err("this program has no such surface plugin".into());
        }
        let number = |name: &str| {
            settings
                .get(name)
                .and_then(|value| value.as_u64())
                .ok_or(format!("'{name}' is missing"))
        };
        let keys = KeyGrid {
            rows: number("rows")? as u8,
            columns: number("columns")? as u8,
            image_width: number("size")? as u16,
            image_height: number("size")? as u16,
        };
        // Named as `jukeletd` names it, and refused as it refuses a name that is not a key.
        let id = match settings.get("id") {
            None => "deck".to_owned(),
            Some(id) => (id.as_str())
                .and_then(|id| id.parse::<Slug>().ok())
                .ok_or(format!(
                    "'id' is a name of lower-case letters, digits and hyphens; found {id}"
                ))?
                .to_string(),
        };
        let device = Deck {
            id,
            name: "Virtual deck".into(),
            keys,
        };
        let surface = Rc::new(RefCell::new(VirtualSurface::new(vec![device], host)));
        *self.surface.borrow_mut() = Some(surface.clone());
        self.surfaces.borrow_mut().push(surface.clone());
        Ok(Box::new(Shared(surface)))
    }

    fn findable(&self) -> Vec<jukelet_host::node::Findable> {
        self.findable.borrow().clone()
    }

    fn integration(
        &self,
        plugin: &Slug,
        _: &Settings,
        host: Box<dyn HostApi>,
    ) -> Result<Box<dyn Integration>, String> {
        if plugin.as_str() != "simulated-integration" {
            return Err("this program has no such integration plugin".into());
        }
        let integration = Rc::new(RefCell::new(SimulatedIntegration::new(host)));
        *self.integration.borrow_mut() = Some(integration.clone());
        Ok(Box::new(Shared(integration)))
    }
}

/// What a program gives its node so that the API can change the configuration: the changes are written into the
/// household's documents, with their history (ADR 0044), and the configuration they make is applied with these plugins.
pub struct Kept {
    pub editor: jukelet_host::config::editor::Editor,
    pub plugins: Simulators,
}

impl jukelet_host::node::Configuration for Kept {
    fn folder(&self) -> Option<std::path::PathBuf> {
        Some(self.editor.folder())
    }

    fn change(
        &mut self,
        node: &mut Node,
        change: &jukelet_api::config::Change,
        author: jukelet_host::node::Author,
    ) -> Result<Option<jukelet_host::config::editor::Stepped>, jukelet_api::error::Error> {
        self.editor
            .change_stepped(node, &self.plugins, change, author)
            .map(|(_, stepped)| stepped)
    }
    fn preview(
        &mut self,
        node: &Node,
        edits: &[jukelet_api::config::Edit],
    ) -> Result<jukelet_host::node::Previewed, jukelet_api::error::Error> {
        self.editor.preview(node, edits)
    }
    fn written(
        &mut self,
        _: &Node,
    ) -> Result<jukelet_host::config::commands::Layered, jukelet_api::error::Error> {
        self.editor.written()
    }
    fn overrides(
        &mut self,
        _: &Node,
    ) -> Result<jukelet_api::config::Overridden, jukelet_api::error::Error> {
        self.editor.overrides()
    }
    fn current(
        &mut self,
        node: &Node,
    ) -> Result<jukelet_api::config::Current, jukelet_api::error::Error> {
        self.editor.current(node.config().configuration_history)
    }
    fn history(
        &mut self,
        node: &Node,
        after: Option<&str>,
    ) -> Result<jukelet_api::config::Steps, jukelet_api::error::Error> {
        self.editor
            .history(node.config().configuration_history, after)
    }
    fn last_step(
        &mut self,
        who: &jukelet_api::audit::Who,
        session: Option<&str>,
    ) -> Result<(String, Vec<Vec<String>>), jukelet_api::error::Error> {
        self.editor.last_step(who, session)
    }
    fn take_back(
        &mut self,
        node: &mut Node,
        steps: jukelet_host::node::TakeBack,
        author: jukelet_host::node::Author,
    ) -> Result<(), jukelet_api::error::Error> {
        self.editor
            .take_back(node, &self.plugins, &steps, author)
            .map(|_| ())
    }
    fn delete_history(&mut self, node: &Node) -> Result<(), jukelet_api::error::Error> {
        self.editor
            .delete_history(node.config().configuration_history)
    }
}

/// A started node with its simulated devices.
pub struct Household {
    pub node: Node,
    pub output: Rc<RefCell<SimulatedOutput>>,
    pub surface: Rc<RefCell<VirtualSurface>>,
    pub plugins: Simulators,
}

pub fn household(document: &str) -> Household {
    household_of(&parse(document, "home.yaml").expect("the document is valid"))
}

/// A household of a configuration validated by the test itself.
pub fn household_of(config: &Config) -> Household {
    let plugins = Simulators::default();
    let node = Node::start(config, &plugins, None).expect("the node starts");
    household_with_node(node, plugins)
}

/// A household with the simulators given, as when a test set what they answer before the node starts.
pub fn household_with(document: &str, plugins: Simulators) -> Household {
    let config = parse(document, "home.yaml").expect("the document is valid");
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    household_with_node(node, plugins)
}

/// A household whose node keeps its state and its cache in `folder`, with the simulators given.
pub fn household_in(document: &str, folder: &std::path::Path, plugins: Simulators) -> Household {
    let config = parse(document, "home.yaml").expect("the document is valid");
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).expect("the cache opens");
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    let node =
        Node::start_cached(folder, store, cache, &config, &plugins, None).expect("the node starts");
    household_with_node(node, plugins)
}

fn household_with_node(node: Node, plugins: Simulators) -> Household {
    let output = plugins
        .output
        .borrow()
        .clone()
        .expect("the output was created");
    let surface = plugins
        .surface
        .borrow()
        .clone()
        .expect("the surface was created");
    Household {
        node,
        output,
        surface,
        plugins,
    }
}

impl Household {
    /// What a key of the deck shows.
    pub fn key(&self, row: u8, column: u8) -> Option<Image> {
        self.surface.borrow().image("deck", row, column).cloned()
    }

    pub fn press(&mut self, row: u8, column: u8) -> Vec<Event> {
        self.surface
            .borrow_mut()
            .press("deck", row, column)
            .unwrap();
        self.node.pump();
        self.node.take_events()
    }

    /// Lets the simulated output take one step.
    pub fn tick(&mut self) -> Vec<Event> {
        self.output.borrow_mut().tick();
        self.node.pump();
        self.node.take_events()
    }
}

/// The image the renderer makes of a tile at the deck's size: what the surface must have received.
pub fn drawn(icon: Option<&str>, label: &str, live: Live) -> Option<Image> {
    drawn_tile(&Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        live,
        ..Tile::default()
    })
}

/// The image of the tile of an item that its source does not have: with the badge that says so.
pub fn unavailable(label: &str, live: Live) -> Option<Image> {
    drawn_tile(&Tile {
        label: label.into(),
        live,
        badges: vec![Badge {
            kind: BadgeKind::Unavailable,
            corner: Corner::TopRight,
        }],
        ..Tile::default()
    })
}

/// The image of the tile of an item that needs a connection that is away: with the offline badge (ADR 0018).
pub fn offline(label: &str, live: Live) -> Option<Image> {
    drawn_tile(&Tile {
        label: label.into(),
        live,
        badges: vec![Badge {
            kind: BadgeKind::Offline,
            corner: Corner::TopRight,
        }],
        ..Tile::default()
    })
}

/// The image the renderer makes of a tile at the deck's size.
pub fn drawn_tile(tile: &Tile) -> Option<Image> {
    let image = render(
        tile,
        None,
        &Profile::new(72),
        &Theme::default(),
        &FontSet::bundled(),
    )
    .unwrap();
    Some(Image {
        width: 72,
        height: 72,
        rgb: image.as_rgb().to_vec(),
    })
}

pub fn item(external: &str) -> ItemId {
    ItemId::derive(&"simulated-source".parse().unwrap(), external)
}

/// The live state of the API as the domain's, to draw the tile a client expects.
pub trait IntoDomain {
    fn into_domain(self) -> Live;
}

impl IntoDomain for jukelet_api::surface::Live {
    fn into_domain(self) -> Live {
        match self {
            Self::Idle => Live::Idle,
            Self::Starting => Live::Starting,
            Self::Playing => Live::Playing,
            Self::Paused => Live::Paused,
            Self::Refused => Live::Refused,
            Self::Failed => Live::Failed,
            Self::Pressed => Live::Pressed,
        }
    }
}

// --- A small HTTP client, so that tests see the wire format -----------------------------------------------

use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub struct Reply {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {:?}", String::from_utf8_lossy(&self.body)))
    }
}

/// One HTTP request on its own connection. `headers` are added to `Host`, unless they name a host themselves.
pub fn request(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &[&str],
    body: &str,
) -> Reply {
    request_within(
        address,
        method,
        path,
        headers,
        body,
        Duration::from_secs(10),
    )
}

/// As [`request`], waiting for the answer as long as `wait`, for a request the server holds while it does others.
pub fn request_within(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &[&str],
    body: &str,
    wait: Duration,
) -> Reply {
    let mut stream = TcpStream::connect(address).expect("the server accepts connections");
    stream.set_read_timeout(Some(wait)).unwrap();
    let mut text = format!(
        "{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !headers
        .iter()
        .any(|header| header.to_lowercase().starts_with("host:"))
    {
        text.push_str(&format!("Host: {address}\r\n"));
    }
    for header in headers {
        text.push_str(&format!("{header}\r\n"));
    }
    stream
        .write_all(format!("{text}\r\n{body}").as_bytes())
        .unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let split = answer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a head and a body");
    let head = String::from_utf8_lossy(&answer[..split]).to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .expect("a status");
    Reply {
        status,
        head,
        body: answer[split + 4..].to_vec(),
    }
}

pub fn get(address: SocketAddr, path: &str) -> Reply {
    request(address, "GET", path, &[], "")
}

pub fn post(address: SocketAddr, path: &str, body: Value) -> Reply {
    request(
        address,
        "POST",
        path,
        &["Content-Type: application/json"],
        &body.to_string(),
    )
}

/// Whether `text` holds `word` as a word of its own: not within a longer run of letters and digits, as an identifier
/// of a revision or a step may hold it by chance (`35fd5b00a2dad9…`).
pub fn names(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}
