//! The plugins this program is built with (ADR 0004): linked into the binary, and handed to the node by the
//! name a configuration calls them.

use jukelet_api::config::{Change, Overridden};
use jukelet_api::error::Error as Refused;
use jukelet_domain::id::Slug;
use jukelet_host::config::Config;
use jukelet_host::config::managed::Managed;
use jukelet_host::config::watch::Watcher;
use jukelet_host::node::{Configuration, LARGEST_KEY, Node, Plugins, Settings};
use jukelet_host::server::Tick;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{
    AcceptedForms, AnnounceStrategies, Clip, Device as OutputDevice, Output, Overlay, PlayRequest,
};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as SurfaceDevice, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::Error;
use jukelet_plugin_local_files::LocalFiles;
use jukelet_plugin_local_output::{LocalOutput, START_VOLUME};
use jukelet_plugin_podcasts::{Feed, Podcasts};
use jukelet_plugin_radio::{RADIO_BROWSER, Radio, Station};
use jukelet_plugin_simulators::{SimulatedOutput, VirtualSurface};
use jukelet_plugin_sonos::Sonos;
use jukelet_plugin_streamdeck::StreamDeck;
use jukelet_plugin_streamdeck::hid::System;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// The linked plugins: `local-files`, `local-output`, `simulated-output`, `sonos`, `virtual-surface` and
/// `streamdeck`.
///
/// The node owns the instances. This list only knows them, so that an instance which a changed configuration
/// drops is gone, and its device with it.
#[derive(Default)]
pub struct Linked {
    /// The simulated outputs that exist, so that the program can let their time pass, each with the clock of its
    /// position if its settings ask for one.
    simulated: RefCell<Vec<Simulated>>,
    /// The Stream Deck plugins that exist, so that the program can have their keys read.
    decks: RefCell<Vec<Weak<RefCell<StreamDeck<System>>>>>,
    /// The Sonos plugins that exist, so that what their speakers did reaches the node.
    speakers: RefCell<Vec<Weak<RefCell<Sonos>>>>,
    /// The node's own audio outputs, so that what they played reaches the node.
    sound: RefCell<Vec<Weak<RefCell<LocalOutput>>>>,
}

/// A simulated output that the program knows, with the clock of its position if it has one.
type Simulated = (Weak<RefCell<SimulatedOutput>>, Option<Clock>);

/// The instances of a list that still exist; those that are gone leave the list.
fn alive<T>(list: &RefCell<Vec<Weak<RefCell<T>>>>) -> Vec<Rc<RefCell<T>>> {
    let mut list = list.borrow_mut();
    list.retain(|known| known.strong_count() > 0);
    list.iter().filter_map(Weak::upgrade).collect()
}

impl Linked {
    /// What the program does each time the node wakes up: every simulated output takes one step of its
    /// transport, the keys of every Stream Deck are read, what Sonos speakers did is handed over, a configuration
    /// that changed on disk is applied, and what the plugins and the node logged is printed.
    ///
    /// The plugins go with it: a changed configuration may need new instances of them, and they are created
    /// on the node's thread, where this runs.
    pub fn ticker(self: Rc<Self>, watcher: Option<Rc<Watcher>>) -> Tick {
        Box::new(move |node: &mut Node| {
            let mut simulated = self.simulated.borrow_mut();
            simulated.retain(|(output, _)| output.strong_count() > 0);
            for (output, clock) in simulated.iter_mut() {
                let Some(output) = output.upgrade() else {
                    continue;
                };
                let mut output = output.borrow_mut();
                output.tick();
                if let Some(clock) = clock {
                    clock.tick(&mut output, Instant::now());
                }
            }
            drop(simulated);
            for deck in alive(&self.decks) {
                let mut deck = deck.borrow_mut();
                deck.poll();
                for line in deck.take_log() {
                    crate::say(&line);
                }
            }
            for speakers in alive(&self.speakers) {
                let mut speakers = speakers.borrow_mut();
                speakers.poll();
                for line in speakers.take_log() {
                    crate::say(&line);
                }
            }
            for sound in alive(&self.sound) {
                let mut sound = sound.borrow_mut();
                sound.poll();
                for line in sound.take_log() {
                    crate::say(&line);
                }
            }
            while let Some(outcome) = watcher.as_ref().and_then(|watcher| watcher.next()) {
                for line in changed(node, &self, outcome) {
                    crate::say(&line);
                }
            }
            for line in node.take_log() {
                crate::say(&line);
            }
        })
    }
}

/// What changes the node's configuration through the API (ADR 0005): the managed layer on disk, the plugins a
/// changed configuration may need, and the watcher of the files, which is told what the program wrote itself.
pub struct Changes {
    pub managed: Managed,
    pub plugins: Rc<Linked>,
    pub watcher: Rc<Watcher>,
    /// What was last listed as overridden, and the configuration the node ran then. A page asks for the list
    /// whenever its surface is redrawn; the files are read for it only when the configuration has changed.
    pub listed: Option<(Config, Overridden)>,
}

impl Configuration for Changes {
    fn change(&mut self, node: &mut Node, change: &Change) -> Result<(), Refused> {
        let layers = self.managed.change(node, &*self.plugins, &change.edits)?;
        self.watcher.expect(layers);
        // An override that changes nothing changes the list and not the configuration.
        self.listed = None;
        crate::say("the configuration was changed through the API and applied");
        Ok(())
    }

    fn overrides(&mut self, node: &Node) -> Result<Overridden, Refused> {
        if let Some((config, listed)) = &self.listed
            && config == node.config()
        {
            return Ok(listed.clone());
        }
        let listed = self.managed.overrides()?;
        self.listed = Some((node.config().clone(), listed.clone()));
        Ok(listed)
    }
}

/// Applies a configuration that changed on disk, as a whole or not at all (S-25), and says in lines for the
/// log what became of it. A configuration that is not valid, or that the node cannot apply, changes nothing.
fn changed(
    node: &mut Node,
    plugins: &Linked,
    outcome: jukelet_host::config::watch::Outcome,
) -> Vec<String> {
    const KEPT: &str = "the configuration changed and was not applied; the node runs as before";
    // What the node refuses is not in the text of a document: a plugin the program does not have, a device
    // that cannot be opened. The same text is not tried again, so the line says what brings another try.
    const REFUSED: &str = "the configuration changed and the node could not apply it; it runs as before, \
                           and tries again when a file changes";
    let with = |first: &str, reasons: Vec<String>| {
        let reasons = reasons.into_iter().map(|reason| format!("  {reason}"));
        std::iter::once(first.to_string()).chain(reasons).collect()
    };
    match outcome {
        Err(problems) => with(KEPT, problems.iter().map(ToString::to_string).collect()),
        Ok(config) => match node.apply(&config, plugins) {
            Ok(true) => vec!["the configuration changed and was applied".into()],
            // The files say again what runs: after a change that was not applied and was taken back.
            Ok(false) => vec!["the configuration is the one that runs".into()],
            Err(reasons) => with(REFUSED, reasons),
        },
    }
}

impl Plugins for Linked {
    /// `local-files` with `settings: { roots: [<folder>] }`. One folder for now. `radio`, with the optional settings
    /// `stations: [{ key, name, url }]` and `directory`: `true` (without it), `false`, or the address of a
    /// radio-browser server; the directory is read with the node's HTTPS client (ADR 0031). `podcasts`, with the
    /// settings `feeds: [{ key, url, name }]`, `name` optional, and the optional `every`, how often a feed is read
    /// again, as `30m` or `2h` (`1h` without it); the feeds are read with the node's HTTPS client too, with the larger
    /// limits of a feed.
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            "radio" => {
                let stations = radio_stations(settings)?;
                let directory = match settings.get("directory") {
                    None => Some(RADIO_BROWSER.to_owned()),
                    Some(value) => match (value.as_bool(), value.as_str()) {
                        (Some(true), _) => Some(RADIO_BROWSER.to_owned()),
                        (Some(false), _) => None,
                        (_, Some(address))
                            if address.starts_with("https://")
                                && jukelet_plugin_radio::web_address(address)
                                && !address.contains(['?', '#']) =>
                        {
                            Some(address.to_owned())
                        }
                        _ => {
                            return Err("'directory' is true, false, or the https address of a radio-browser \
                                        server, without a query"
                                .into());
                        }
                    },
                };
                let fetch: jukelet_plugin_radio::Fetch =
                    std::sync::Arc::new(jukelet_host::http::fetch);
                Ok(Box::new(Radio::new(
                    stations,
                    directory.map(|base| (base, fetch)),
                )))
            }
            "podcasts" => {
                let feeds = podcast_feeds(settings)?;
                let every = match settings.get("every") {
                    None => jukelet_plugin_podcasts::EVERY,
                    Some(every) => {
                        let every = every
                            .as_str()
                            .ok_or("'every' is a time, as '30m' or '2h'")?;
                        jukelet_plugin_podcasts::interval(every)
                            .map_err(|reason| format!("'every': {reason}"))?
                    }
                };
                let fetch: jukelet_plugin_podcasts::Fetch =
                    std::sync::Arc::new(jukelet_host::http::fetch_feed);
                Ok(Box::new(Podcasts::new(feeds, fetch, every)))
            }
            "local-files" => {
                let roots = settings.get("roots").and_then(|roots| roots.as_array());
                match roots.map(Vec::as_slice) {
                    Some([root]) => match root.as_str() {
                        Some(root) => Ok(Box::new(LocalFiles::new(root))),
                        None => Err("'roots' holds folders, as text".into()),
                    },
                    Some(_) => Err("'roots' holds exactly one folder for now".into()),
                    None => Err(
                        "the setting 'roots' is missing: a list with the folder to offer".into(),
                    ),
                }
            }
            _ => Err("this program has no such source plugin".into()),
        }
    }

    /// `simulated-output`: one device, `browser`, that takes any HTTP stream in an encoding that current browsers
    /// play, as a browser tab does. Its volume is the browser's, not the node's. With the setting `speed` (1 to 1000)
    /// its position moves while it plays, that many times as fast as real time, for tests of the program that need
    /// progress (row B2 of `plan-0.2.md`); without it the position stays where it started. `sonos`, with the
    /// optional setting `hosts: [<address>, …]` for speakers that a search on this network does not find: every
    /// Sonos speaker, each named by its room as a word (ADR 0029). `local-output`, with the optional setting `volume`
    /// (0 to 100 per cent, 30 without it): one device, `speaker`, the machine's default sound device, playing local
    /// files and plain HTTP streams (ADR 0030).
    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        match plugin.as_str() {
            "local-output" => {
                let volume = match settings.get("volume") {
                    None => START_VOLUME,
                    Some(volume) => (volume.as_u64())
                        .filter(|volume| *volume <= 100)
                        .ok_or("'volume' is a whole number of per cent, from 0 to 100")?
                        as u8,
                };
                let sound = Rc::new(RefCell::new(LocalOutput::new(volume, host)));
                self.sound.borrow_mut().push(Rc::downgrade(&sound));
                Ok(Box::new(Sound(sound)))
            }
            "sonos" => {
                let hosts = match settings.get("hosts") {
                    None => Vec::new(),
                    Some(list) => (list.as_array())
                        .and_then(|list| {
                            list.iter()
                                .map(|host| host.as_str().map(String::from))
                                .collect::<Option<Vec<_>>>()
                        })
                        .ok_or("'hosts' is a list of addresses, as text")?,
                };
                for host in &hosts {
                    jukelet_plugin_sonos::check_host(host)
                        .map_err(|reason| format!("'hosts': {reason}"))?;
                }
                let speakers = Rc::new(RefCell::new(Sonos::new(hosts, host)));
                self.speakers.borrow_mut().push(Rc::downgrade(&speakers));
                Ok(Box::new(Speakers(speakers)))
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
                };
                let clock = match settings.get("speed") {
                    None => None,
                    Some(speed) => {
                        match speed.as_u64().filter(|speed| (1..=1000).contains(speed)) {
                            Some(speed) => Some(Clock::new(speed)),
                            None => return Err("'speed' is a whole number from 1 to 1000".into()),
                        }
                    }
                };
                let output = Rc::new(RefCell::new(SimulatedOutput::new(vec![device], host)));
                (self.simulated.borrow_mut()).push((Rc::downgrade(&output), clock));
                Ok(Box::new(Shared(output)))
            }
            _ => Err("this program has no such output plugin".into()),
        }
    }

    /// `virtual-surface` with `settings: { rows, columns, size, id }`: one device with that key grid and square keys
    /// of `size` pixels, named `id`, or `deck` without it, so that two of a node can be told apart. `streamdeck`,
    /// without settings: every Stream Deck attached to this machine, each named by its serial number in lower case.
    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        match plugin.as_str() {
            "virtual-surface" => {
                let number = |name: &str, most: u64| match settings
                    .get(name)
                    .and_then(|value| value.as_u64())
                {
                    Some(value) if (1..=most).contains(&value) => Ok(value),
                    Some(value) => Err(format!("'{name}' is between 1 and {most}; found {value}")),
                    None => Err(format!("the setting '{name}' is missing: a whole number")),
                };
                let size = number("size", u64::from(LARGEST_KEY))? as u16;
                let keys = KeyGrid {
                    rows: number("rows", 16)? as u8,
                    columns: number("columns", 16)? as u8,
                    image_width: size,
                    image_height: size,
                };
                let id = match settings.get("id") {
                    None => "deck".to_owned(),
                    Some(value) => match value.as_str().map(str::parse::<Slug>) {
                        Some(Ok(id)) => id.to_string(),
                        _ => {
                            return Err(format!(
                                "'id' is a name of lower-case letters, digits and hyphens, as 'kitchen-deck'; \
                                 found {value}"
                            ));
                        }
                    },
                };
                let device = SurfaceDevice {
                    id,
                    name: "Virtual deck".into(),
                    keys,
                };
                Ok(Box::new(VirtualSurface::new(vec![device], host)))
            }
            // One instance has every deck of the machine. A second would open the same devices again, and
            // where the system allows that, every key would be pressed twice.
            "streamdeck" if !alive(&self.decks).is_empty() => Err(
                "'streamdeck' is every Stream Deck of this machine and can be a surface only once"
                    .into(),
            ),
            "streamdeck" => {
                if let Some(unknown) = settings.keys().next() {
                    return Err(format!(
                        "'streamdeck' has no settings; found '{unknown}'. Brightness is the station's"
                    ));
                }
                let mut plugin = StreamDeck::new(System::new()?, host);
                for line in plugin.take_log() {
                    crate::say(&line);
                }
                let plugin = Rc::new(RefCell::new(plugin));
                self.decks.borrow_mut().push(Rc::downgrade(&plugin));
                Ok(Box::new(Decks(plugin)))
            }
            _ => Err("this program has no such surface plugin".into()),
        }
    }
}

/// A simulated output that the node uses and the program keeps a hand on.
struct Shared(Rc<RefCell<SimulatedOutput>>);

impl Output for Shared {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, Error> {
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
}

/// The Sonos speakers, which the node plays on and the program polls.
struct Speakers(Rc<RefCell<Sonos>>);

impl Output for Speakers {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, Error> {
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
}

/// The node's own audio output, which the node plays on and the program polls.
struct Sound(Rc<RefCell<LocalOutput>>);

impl Output for Sound {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, Error> {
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
}

/// The Stream Decks, which the node draws on and the program has read.
struct Decks(Rc<RefCell<StreamDeck<System>>>);

impl Surface for Decks {
    fn devices(&mut self) -> Result<Vec<SurfaceDevice>, Error> {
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

/// The stations of the setting `stations` of the radio source, a list, in the order written.
fn radio_stations(settings: &Settings) -> Result<Vec<Station>, String> {
    let Some(stations) = settings.get("stations") else {
        return Ok(Vec::new());
    };
    let stations = stations
        .as_array()
        .ok_or("'stations' is a list of { key, name, url }")?;
    let mut found: Vec<Station> = Vec::new();
    for (index, station) in stations.iter().enumerate() {
        let text = |field: &str| {
            (station.get(field))
                .and_then(|value| value.as_str())
                .map(str::to_owned)
                .ok_or(format!(
                    "the station at {index} of 'stations' needs '{field}', as text"
                ))
        };
        let station = Station {
            key: text("key")?,
            name: text("name")?,
            url: text("url")?,
        };
        station
            .check()
            .map_err(|reason| format!("'stations': {reason}"))?;
        if found.iter().any(|other| other.key == station.key) {
            return Err(format!(
                "'stations': the key '{}' is given twice",
                station.key
            ));
        }
        found.push(station);
    }
    Ok(found)
}

/// The feeds of the setting `feeds` of the source `podcasts`, each checked, in the order written.
fn podcast_feeds(settings: &Settings) -> Result<Vec<Feed>, String> {
    let feeds = settings
        .get("feeds")
        .ok_or("the setting 'feeds' is missing: a list of { key, url, name }")?
        .as_array()
        .ok_or("'feeds' is a list of { key, url, name }")?;
    let mut found: Vec<Feed> = Vec::new();
    for (index, feed) in feeds.iter().enumerate() {
        let text = |field: &str| match feed.get(field) {
            None => Ok(None),
            Some(value) => value
                .as_str()
                .map(|text| Some(text.to_owned()))
                .ok_or(format!(
                    "'{field}' of the feed at {index} of 'feeds' is text"
                )),
        };
        let needed = |field: &str| {
            text(field)?.ok_or(format!(
                "the feed at {index} of 'feeds' needs '{field}', as text"
            ))
        };
        let feed = Feed {
            key: needed("key")?,
            url: needed("url")?,
            name: text("name")?,
        };
        feed.check()
            .map_err(|reason| format!("'feeds': {reason}"))?;
        if found.iter().any(|other| other.key == feed.key) {
            return Err(format!("'feeds': the key '{}' is given twice", feed.key));
        }
        found.push(feed);
    }
    Ok(found)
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
    use jukelet_plugin_api::types::{Encoding, LocalFile, PlayableForm};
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
        }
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
