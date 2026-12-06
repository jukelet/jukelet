//! Jukelet host for a web browser: a node compiled to WebAssembly, with the household and the catalogue the page
//! gives it (ADR 0037).
//!
//! The page calls the node through [`WebNode`] instead of HTTP: a command or a query by its name, with the same
//! JSON the API takes, and gets back what the API would answer, with its HTTP status. Time passes when the page
//! calls [`WebNode::tick`], which also gives the changes a stream subscriber would receive.

use jukelet_api::Operation;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::playback::{NowPlaying, Stop};
use jukelet_api::surface::{Press, Screen};
use jukelet_domain::id::{ItemId, Slug};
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
    fn entry(&self, base: &str) -> Entry {
        let made = match &self.file {
            Some(file) => {
                let url = match file.starts_with("https://") || file.starts_with("http://") {
                    true => file.clone(),
                    false => format!("{base}{file}"),
                };
                let form = PlayableForm::HttpStream(HttpStream {
                    url,
                    encoding: Encoding::default(),
                    live: false,
                });
                Entry::track(&self.id, &self.title, form)
            }
            None => {
                let entries = self.entries.iter().map(|entry| entry.entry(base)).collect();
                Entry::folder(&self.id, &self.title, entries)
            }
        };
        match self.kind.as_deref().and_then(kind) {
            Some(kind) => made.with_kind(Some(kind)),
            None => made,
        }
    }

    /// The icons of this entry and of those inside it, by the identifier the node gives them.
    fn icons(&self, icons: &mut Vec<(ItemId, String)>) {
        if let Some(icon) = &self.icon {
            icons.push((ItemId::derive(&library_kind(), &self.id), icon.clone()));
        }
        self.entries.iter().for_each(|entry| entry.icons(icons));
    }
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
                let roots = (self.catalogue.library.iter()).map(|entry| entry.entry(&self.base));
                Ok(Box::new(SimulatedSource::new(roots.collect())))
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
                let number = |name: &str| settings.get(name).and_then(|value| value.as_u64());
                let size = number("size").unwrap_or(96).min(u64::from(LARGEST_KEY)) as u16;
                let keys = KeyGrid {
                    rows: number("rows").unwrap_or(3) as u8,
                    columns: number("columns").unwrap_or(5) as u8,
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
            body: serde_json::to_value(value).unwrap_or_default(),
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
            body: serde_json::to_value(error).unwrap_or_default(),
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
}

#[wasm_bindgen]
impl WebNode {
    /// Starts a node with the household's `configuration` (YAML, without `items`) and the page's `catalogue` (JSON);
    /// `base` is the address below which the page serves its files. What stops it is said, a problem a line.
    #[wasm_bindgen(constructor)]
    pub fn new(base: &str, configuration: &str, catalogue: &str) -> Result<WebNode, String> {
        let catalogue: Catalogue =
            serde_json::from_str(catalogue).map_err(|error| format!("the catalogue: {error}"))?;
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
        match name {
            Press::NAME => answer(body::<Press>(json).and_then(|press| self.node.press(&press))),
            Stop::NAME => answer(body::<Stop>(json).and_then(|stop| self.node.stop(&stop))),
            _ => answer::<()>(Err(unknown(name))),
        }
    }

    /// A query by its name, with its parameters as a URL's query string.
    pub fn query(&mut self, name: &str, search: &str) -> String {
        match name {
            Screen::NAME => {
                answer(query::<Screen>(search).and_then(|query| self.node.screen(&query)))
            }
            NowPlaying::NAME => {
                answer(query::<NowPlaying>(search).and_then(|query| self.node.now_playing(&query)))
            }
            _ => answer::<()>(Err(unknown(name))),
        }
    }

    /// The PNG of a tile's image by its hash.
    pub fn tile(&self, hash: &str) -> Option<Vec<u8>> {
        self.node.tile(hash)
    }

    /// Lets `elapsed` milliseconds pass and gives the stream's messages since the last call, as JSON.
    pub fn tick(&mut self, elapsed: f64) -> String {
        self.node
            .advance(Duration::from_secs_f64(elapsed.max(0.0) / 1000.0));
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

    /// The page's player says how far the item it plays has played, and how long it is, in milliseconds.
    pub fn played(&mut self, elapsed_ms: f64, duration_ms: Option<f64>) {
        if let Some(output) = self.output() {
            let duration = duration_ms.filter(|ms| ms.is_finite()).map(|ms| ms as u64);
            output
                .borrow_mut()
                .report_position(DEVICE, elapsed_ms.max(0.0) as u64, duration);
        }
        self.node.pump();
    }

    /// The page's player came to the end of the item it played.
    pub fn ended(&mut self) {
        if let Some(output) = self.output() {
            let _ = output.borrow_mut().finish(DEVICE);
        }
        self.node.pump();
    }

    /// What the node wrote to its log since the last call, a line each.
    pub fn log(&mut self) -> Vec<String> {
        self.node.take_log()
    }
}
