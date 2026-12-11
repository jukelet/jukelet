//! Jukelet host for a web browser: a node compiled to WebAssembly, with the household and the catalogue the page
//! gives it (ADR 0037).
//!
//! The page calls the node through [`WebNode`] instead of HTTP: a command or a query by its name, with the same
//! JSON the API takes, and gets back what the API would answer, with its HTTP status. Time passes when the page
//! calls [`WebNode::tick`], which also gives the changes a stream subscriber would receive. The page asks as
//! [`Caller::local`]: the node runs in the page, so whoever has the page has the machine the node runs on.

use jukelet_api::Operation;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::playback::{NowPlaying, Stop};
use jukelet_api::surface::{Press, Screen};
use jukelet_domain::id::{ItemId, Slug};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{LARGEST_KEY, Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{
    AcceptedForms, AnnounceStrategies, Clip, Device as OutputDevice, Output, Overlay, PlayRequest,
};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as SurfaceDevice, KeyGrid, Surface};
use jukelet_plugin_api::types::{
    Encoding, Error as PluginError, HttpStream, ItemKind, PlayableForm,
};
use jukelet_plugin_radio::{Radio, Station};
use jukelet_plugin_simulators::{Node as Entry, SimulatedOutput, SimulatedSource, VirtualSurface};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;
use wasm_bindgen::prelude::*;

/// What the page offers its node: the entries of the source `demo-library`, a tree of folders with things to play
/// in them, and the stations of the source `radio`. Fields the node does not read are left to the page, which may
/// keep there how it makes its files.
#[derive(Deserialize, Default)]
struct Catalogue {
    #[serde(default)]
    library: Vec<CatalogueEntry>,
    #[serde(default)]
    stations: Vec<CatalogueStation>,
}

/// An entry of the library: something to play where it has a `file`, a folder of `entries` otherwise.
#[derive(Deserialize)]
struct CatalogueEntry {
    /// The entry's identifier in the source, unique in the whole library: a placement names it as its `path`.
    id: String,
    title: String,
    /// An emoji the entry's tile shows wherever it appears.
    #[serde(default)]
    icon: Option<String>,
    /// The address of its sound: absolute, or relative to the base the page gives.
    #[serde(default)]
    file: Option<String>,
    /// What it is, in the words of the plugin contract (`podcast`, `episode`, `album`, `track` …); a folder or a
    /// track without it.
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    entries: Vec<CatalogueEntry>,
}

/// A radio station: its key (the identifier is `station/<key>`), its name and the address of its stream.
#[derive(Deserialize)]
struct CatalogueStation {
    key: String,
    name: String,
    url: String,
    #[serde(default)]
    icon: Option<String>,
}

fn kind(word: &str) -> Option<ItemKind> {
    Some(match word {
        "artist" => ItemKind::Artist,
        "album" => ItemKind::Album,
        "track" => ItemKind::Track,
        "playlist" => ItemKind::Playlist,
        "podcast" => ItemKind::Podcast,
        "episode" => ItemKind::Episode,
        "station" => ItemKind::Station,
        "file" => ItemKind::File,
        "folder" => ItemKind::Folder,
        _ => return None,
    })
}

impl CatalogueEntry {
    fn entry(&self, base: &str) -> Result<Entry, String> {
        let made = match &self.file {
            Some(file) => {
                let url = address(base, file)
                    .ok_or_else(|| format!("{}: '{file}' is not an address of the web", self.id))?;
                let form = PlayableForm::HttpStream(HttpStream {
                    url,
                    encoding: Encoding::default(),
                    live: false,
                });
                Entry::track(&self.id, &self.title, form)
            }
            None => {
                let entries = (self.entries.iter())
                    .map(|entry| entry.entry(base))
                    .collect::<Result<_, _>>()?;
                Entry::folder(&self.id, &self.title, entries)
            }
        };
        Ok(match self.kind.as_deref().and_then(kind) {
            Some(kind) => made.with_kind(Some(kind)),
            None => made,
        })
    }

    /// The identifiers of this entry and of those inside it.
    fn ids<'a>(&'a self, ids: &mut Vec<&'a str>) {
        ids.push(&self.id);
        self.entries.iter().for_each(|entry| entry.ids(ids));
    }

    /// The icons of this entry and of those inside it, by the identifier the node gives them.
    fn icons(&self, icons: &mut Vec<(ItemId, String)>) {
        if let Some(icon) = &self.icon {
            icons.push((ItemId::derive(&library_kind(), &self.id), icon.clone()));
        }
        self.entries.iter().for_each(|entry| entry.icons(icons));
    }
}

/// A file's address as the page's player takes it: an address of the web as it is, one from the root of the page's
/// site (`/…`) or without a scheme (`//…`) completed from `base`, and anything else below `base`. `None` for an
/// address with a scheme that is not the web's (`data:`, `blob:`, `file:`), which the node's player cannot open.
fn address(base: &str, file: &str) -> Option<String> {
    if file.is_empty() {
        return None;
    }
    let begins = |prefix: &str| {
        (file.get(..prefix.len())).is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    // The scheme in lower case, as the player and the output's accepted schemes name it.
    if begins("https://") || begins("http://") {
        let (scheme, rest) = file.split_once("://")?;
        return Some(format!("{}://{rest}", scheme.to_ascii_lowercase()));
    }
    let (scheme, rest) = base.split_once("://")?;
    if let Some(elsewhere) = file.strip_prefix("//") {
        return Some(format!("{scheme}://{elsewhere}"));
    }
    if let Some(path) = file.strip_prefix('/') {
        let host = rest.split('/').next().unwrap_or(rest);
        return Some(format!("{scheme}://{host}/{path}"));
    }
    // A scheme as the URL standard has it: a letter, then letters, digits, `+`, `-` and `.`.
    let has_scheme = file.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && (scheme.chars()).all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    (!has_scheme).then(|| format!("{base}{file}"))
}

fn library_kind() -> Slug {
    LIBRARY.parse().expect("the plugin's name is a slug")
}

/// The plugin that offers the page's library.
const LIBRARY: &str = "demo-library";

/// The configuration the page gave, with the icons of the catalogue as overrides of their items (`items:`), which
/// the page's configuration therefore leaves out.
fn configured(configuration: &str, catalogue: &Catalogue) -> String {
    let mut icons = Vec::new();
    catalogue
        .library
        .iter()
        .for_each(|entry| entry.icons(&mut icons));
    let radio: Slug = "radio".parse().expect("the plugin's name is a slug");
    for station in &catalogue.stations {
        if let Some(icon) = &station.icon {
            icons.push((
                ItemId::derive(&radio, &format!("station/{}", station.key)),
                icon.clone(),
            ));
        }
    }
    if icons.is_empty() {
        return configuration.to_owned();
    }
    let mut text = format!("{configuration}\nitems:\n");
    for (id, icon) in icons {
        let quoted = serde_json::to_string(&icon).expect("a text is plain data");
        text.push_str(&format!("  {id}: {{ core.icon: {{ emoji: {quoted} }} }}\n"));
    }
    text
}

/// The plugins of the browser's node, made by the name the configuration calls them.
struct Browser {
    /// The address below which the page serves its files, ending with `/`.
    base: String,
    catalogue: Catalogue,
    simulated: RefCell<Vec<Weak<RefCell<SimulatedOutput>>>>,
}

impl Plugins for Browser {
    fn source(&self, plugin: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            LIBRARY => {
                let roots = (self.catalogue.library.iter())
                    .map(|entry| entry.entry(&self.base))
                    .collect::<Result<_, _>>()
                    .map_err(|said| format!("the catalogue: {said}"))?;
                Ok(Box::new(SimulatedSource::new(roots)))
            }
            "radio" => {
                let stations = (self.catalogue.stations.iter())
                    .map(|station| Station {
                        key: station.key.clone(),
                        name: station.name.clone(),
                        url: station.url.clone(),
                    })
                    .collect();
                Ok(Box::new(Radio::new(stations, None)))
            }
            _ => Err("the browser's node has no such source plugin".into()),
        }
    }

    fn output(
        &self,
        plugin: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        match plugin.as_str() {
            "simulated-output" => {
                let words = |list: &[&str]| list.iter().map(|word| String::from(*word)).collect();
                let accepts = AcceptedForms {
                    http_schemes: vec!["http".into(), "https".into()],
                    containers: words(&["adts", "flac", "mp3", "mp4", "ogg", "wav"]),
                    codecs: words(&["aac", "flac", "mp3", "opus", "pcm", "vorbis"]),
                    ..AcceptedForms::default()
                };
                let device = OutputDevice {
                    id: DEVICE.into(),
                    name: "Browser".into(),
                    accepts,
                    volume: false,
                    announce: AnnounceStrategies {
                        pause_resume: true,
                        when_silent: true,
                        ..AnnounceStrategies::default()
                    },
                    // The browser is the only device, with nothing to group with.
                    grouping: false,
                    coordinator: None,
                };
                let output = Rc::new(RefCell::new(SimulatedOutput::new(vec![device], host)));
                self.simulated.borrow_mut().push(Rc::downgrade(&output));
                Ok(Box::new(Shared(output)))
            }
            _ => Err("the browser's node has no such output plugin".into()),
        }
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        match plugin.as_str() {
            "virtual-surface" => {
                // As `jukeletd` takes them, but with the panel of the website's demo where one is left out.
                let number = |name: &str, most: u64, otherwise: u64| match settings.get(name) {
                    None => Ok(otherwise),
                    Some(value) => match value.as_u64() {
                        Some(value) if (1..=most).contains(&value) => Ok(value),
                        _ => Err(format!("'{name}' is between 1 and {most}; found {value}")),
                    },
                };
                let size = number("size", u64::from(LARGEST_KEY), 96)? as u16;
                let keys = KeyGrid {
                    rows: number("rows", 16, 3)? as u8,
                    columns: number("columns", 16, 5)? as u8,
                    image_width: size,
                    image_height: size,
                };
                let device = SurfaceDevice {
                    id: "deck".into(),
                    name: "Virtual deck".into(),
                    keys,
                };
                Ok(Box::new(VirtualSurface::new(vec![device], host)))
            }
            _ => Err("the browser's node has no such surface plugin".into()),
        }
    }
}

/// A simulated output that the node uses and the page's clock moves on.
struct Shared(Rc<RefCell<SimulatedOutput>>);

impl Output for Shared {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, PluginError> {
        self.0.borrow_mut().devices()
    }
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), PluginError> {
        self.0.borrow_mut().play(device, request)
    }
    fn stop(&mut self, device: String) -> Result<(), PluginError> {
        self.0.borrow_mut().stop(device)
    }
    fn pause(&mut self, device: String) -> Result<(), PluginError> {
        self.0.borrow_mut().pause(device)
    }
    fn resume(&mut self, device: String) -> Result<(), PluginError> {
        self.0.borrow_mut().resume(device)
    }
    fn announce(
        &mut self,
        device: String,
        clip: Clip,
        strategy: Overlay,
    ) -> Result<(), PluginError> {
        self.0.borrow_mut().announce(device, clip, strategy)
    }
    fn volume(&mut self, device: String) -> Result<u8, PluginError> {
        self.0.borrow_mut().volume(device)
    }
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), PluginError> {
        self.0.borrow_mut().set_volume(device, percent)
    }
    fn join(&mut self, device: String, coordinator: String) -> Result<(), PluginError> {
        self.0.borrow_mut().join(device, coordinator)
    }
    fn leave(&mut self, device: String) -> Result<(), PluginError> {
        self.0.borrow_mut().leave(device)
    }
}

/// The answer to a command or a query: the HTTP status the API would give, and its body as JSON.
#[derive(Serialize)]
struct Answer {
    status: u16,
    body: serde_json::Value,
}

fn answer<T: Serialize>(result: Result<T, Error>) -> String {
    let answer = match result {
        Ok(value) => Answer {
            status: 200,
            body: serde_json::to_value(value).expect("an answer is plain data"),
        },
        Err(error) => Answer {
            status: match error.kind {
                ErrorKind::Validation => 400,
                ErrorKind::Permission | ErrorKind::Restriction => 403,
                ErrorKind::NotPlayable => 422,
                ErrorKind::Conflict => 409,
                ErrorKind::ConfirmationPending => 202,
                ErrorKind::Unavailable => 503,
            },
            body: serde_json::to_value(error).expect("an error is plain data"),
        },
    };
    serde_json::to_string(&answer).expect("an answer is plain data")
}

fn malformed(said: String) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message: said,
        reason: Some("malformed".into()),
    }
}

fn unknown(name: &str) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message: format!("no operation is named {name}"),
        reason: Some("unknown".into()),
    }
}

fn body<T: DeserializeOwned>(json: &str) -> Result<T, Error> {
    serde_json::from_str(json).map_err(|error| malformed(error.to_string()))
}

fn query<T: DeserializeOwned>(search: &str) -> Result<T, Error> {
    serde_urlencoded::from_str(search).map_err(|error| malformed(error.to_string()))
}

/// The browser's device: the page's own player.
const DEVICE: &str = "browser";

/// What the browser's device was handed, for the page's player.
#[derive(Serialize)]
struct Handed {
    play: u64,
    url: String,
    start_ms: u64,
    playing: bool,
}

/// The node of the demo, in the page.
#[wasm_bindgen]
pub struct WebNode {
    node: Node,
    plugins: Rc<Browser>,
    position: u64,
}

impl WebNode {
    /// The simulated output that the node plays on.
    fn output(&self) -> Option<Rc<RefCell<SimulatedOutput>>> {
        (self.plugins.simulated.borrow().iter()).find_map(Weak::upgrade)
    }

    /// The output, if the browser's device plays `play` now. The page gives the number it had from `device`, as a
    /// JavaScript number.
    fn playing(&self, play: f64) -> Option<Rc<RefCell<SimulatedOutput>>> {
        let output = self.output()?;
        let now = output.borrow().current(DEVICE)?.0;
        #[allow(clippy::cast_precision_loss)]
        let same = now as f64 == play;
        same.then_some(output)
    }
}

#[wasm_bindgen]
impl WebNode {
    /// Starts a node with the household's `configuration` (YAML, without `items`) and the page's `catalogue` (JSON);
    /// `base` is the address below which the page serves its files. What stops it is said, a problem a line.
    #[wasm_bindgen(constructor)]
    pub fn new(base: &str, configuration: &str, catalogue: &str) -> Result<WebNode, String> {
        let catalogue: Catalogue =
            serde_json::from_str(catalogue).map_err(|error| format!("the catalogue: {error}"))?;
        // The node keeps the catalogue's icons as the configuration's items, so the page's household has none,
        // and an entry's identifier names one item.
        if configuration.lines().any(|line| line.starts_with("items:")) {
            return Err("the household has `items`: the browser's node makes them from the catalogue's icons".into());
        }
        let mut ids = Vec::new();
        catalogue
            .library
            .iter()
            .for_each(|entry| entry.ids(&mut ids));
        ids.sort_unstable();
        if let Some(twice) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(format!(
                "the catalogue: the identifier '{}' is used twice",
                twice[0]
            ));
        }
        let text = configured(configuration, &catalogue);
        let config = parse(&text, "the demo configuration").map_err(|problems| {
            (problems.iter())
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        let base = if base.ends_with('/') {
            base.to_owned()
        } else {
            format!("{base}/")
        };
        if !(base.starts_with("https://") || base.starts_with("http://")) {
            return Err(format!("the page's address is not one of the web: {base}"));
        }
        let plugins = Rc::new(Browser {
            base,
            catalogue,
            simulated: RefCell::default(),
        });
        let mut node =
            Node::start(&config, plugins.as_ref(), None).map_err(|problems| problems.join("\n"))?;
        node.take_changes();
        Ok(WebNode {
            node,
            plugins,
            position: 0,
        })
    }

    /// A command by its name, with its body as JSON: `{"status": …, "body": …}` as JSON.
    pub fn command(&mut self, name: &str, json: &str) -> String {
        let caller = Caller::local();
        match name {
            Press::NAME => {
                answer(body::<Press>(json).and_then(|press| self.node.press(&caller, &press)))
            }
            Stop::NAME => {
                answer(body::<Stop>(json).and_then(|stop| self.node.stop(&caller, &stop)))
            }
            _ => answer::<()>(Err(unknown(name))),
        }
    }

    /// A query by its name, with its parameters as a URL's query string.
    pub fn query(&mut self, name: &str, search: &str) -> String {
        let caller = Caller::local();
        match name {
            Screen::NAME => {
                answer(query::<Screen>(search).and_then(|query| self.node.screen(&caller, &query)))
            }
            NowPlaying::NAME => answer(
                query::<NowPlaying>(search)
                    .and_then(|query| self.node.now_playing(&caller, &query)),
            ),
            _ => answer::<()>(Err(unknown(name))),
        }
    }

    /// The PNG of a tile's image by its hash.
    pub fn tile(&self, hash: &str) -> Option<Vec<u8>> {
        self.node.tile(&Caller::local(), hash)
    }

    /// Lets `elapsed` milliseconds pass and gives the stream's messages since the last call, as JSON.
    pub fn tick(&mut self, elapsed: f64) -> String {
        self.node
            .advance(Duration::try_from_secs_f64(elapsed / 1000.0).unwrap_or_default());
        let mut simulated = self.plugins.simulated.borrow_mut();
        simulated.retain(|output| output.strong_count() > 0);
        for output in simulated.iter().filter_map(Weak::upgrade) {
            output.borrow_mut().tick();
        }
        drop(simulated);
        self.node.pump();
        self.node.take_events();
        let messages: Vec<_> = (self.node.take_changes().into_iter())
            .map(|event| {
                self.position += 1;
                jukelet_api::stream::Message {
                    position: self.position,
                    event,
                }
            })
            .collect();
        serde_json::to_string(&messages).expect("messages are plain data")
    }

    /// What the browser's device was handed to play, as JSON: `{"play": …, "url": …, "start_ms": …, "playing": …}`,
    /// where `playing` says whether the device is to sound now (not starting and not paused); `null` while it has
    /// nothing to play.
    pub fn device(&self) -> String {
        let handed = self.output().and_then(|output| {
            let output = output.borrow();
            let (play, playing) = output.current(DEVICE)?;
            let taken = output.taken(DEVICE)?;
            let url = match &taken.form {
                PlayableForm::HttpStream(stream) => stream.url.clone(),
                _ => return None,
            };
            Some(Handed {
                play,
                url,
                start_ms: taken.start_ms,
                playing,
            })
        });
        serde_json::to_string(&handed).expect("what was handed is plain data")
    }

    /// The page's player says how far `play` (as [`WebNode::device`] named it) has played, and how long it is, in
    /// milliseconds. Whether it was the item the device plays now: a report of one played before is passed over.
    pub fn played(&mut self, play: f64, elapsed_ms: f64, duration_ms: Option<f64>) -> bool {
        let Some(output) = self.playing(play) else {
            return false;
        };
        let duration = duration_ms.filter(|ms| ms.is_finite()).map(|ms| ms as u64);
        output
            .borrow_mut()
            .report_position(DEVICE, elapsed_ms.max(0.0) as u64, duration);
        self.node.pump();
        true
    }

    /// The page's player came to the end of `play`. Whether that ended what the device plays now: the end of an
    /// item played before is passed over, and so is an end the device could not take.
    pub fn ended(&mut self, play: f64) -> bool {
        let Some(output) = self.playing(play) else {
            return false;
        };
        let taken = output.borrow_mut().finish(DEVICE).is_ok();
        self.node.pump();
        taken
    }

    /// What the node wrote to its log since the last call, a line each.
    pub fn log(&mut self) -> Vec<String> {
        self.node.take_log()
    }
}
