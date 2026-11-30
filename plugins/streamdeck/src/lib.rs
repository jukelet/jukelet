//! The Stream Deck surface plugin: Elgato Stream Deck devices attached to the node.
//!
//! The protocol is in `jukelet-plugin-streamdeck-protocol`; this crate is the host transport of ADR 0003. It
//! finds the devices, sends them the reports the protocol part writes, and turns the reports they send into
//! key presses for the host.
//!
//! [`StreamDeck`] works on a [`Bus`], which is the system's HID layer in a program ([`hid::System`]) and a
//! script in tests. It starts no thread: the program calls [`StreamDeck::poll`] regularly, and that is when
//! keys are read.
//!
//! The 15-key and the 32-key devices are covered. A device is named by its serial number in lower case.
//! A device may be plugged in and unplugged while the plugin runs (F-CS-4): it looks at what is attached once
//! in [`LOOK`], and a device that stops answering is forgotten at once and found again at the next look.

pub mod hid;

use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::surface::{Device, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::Error;
use jukelet_plugin_streamdeck_protocol::{
    FEATURE_LENGTH, INPUT_LENGTH, Keys, Model, SERIAL_REPORT, VENDOR, brightness, serial, show_logo,
};
use std::time::{Duration, Instant};

/// How often the plugin looks for devices that were plugged in. A surface is to show its screen within three
/// seconds of its cable going in (S-26), and a deck takes about two of them before the system sees it.
pub const LOOK: Duration = Duration::from_millis(250);

/// A device the bus sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// What the bus opens the device by.
    pub path: String,
    pub vendor: u16,
    pub product: u16,
}

/// The device did not take or give a report: it is unplugged, or another program holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lost;

/// Where devices are found and opened.
pub trait Bus {
    type Link: Link;

    /// The HID devices that are attached now, or nothing if the system could not say. A bus may leave out
    /// what is not of the vendor [`VENDOR`](jukelet_plugin_streamdeck_protocol::VENDOR).
    fn list(&mut self) -> Option<Vec<Found>>;

    /// Opens a device; the error says why not, in words for a log.
    fn open(&mut self, found: &Found) -> Result<Self::Link, String>;
}

/// An open device.
pub trait Link {
    /// Sends an output report; its first byte is the report's number.
    fn write(&mut self, report: &[u8]) -> Result<(), Lost>;

    /// Sends a feature report; its first byte is the report's number.
    fn send_feature(&mut self, report: &[u8]) -> Result<(), Lost>;

    /// Reads the feature report with this number into `report` and returns its length.
    fn read_feature(&mut self, number: u8, report: &mut [u8]) -> Result<usize, Lost>;

    /// Reads an input report that is waiting into `report` and returns its length, or 0 if none is waiting.
    /// It does not wait.
    fn read(&mut self, report: &mut [u8]) -> Result<usize, Lost>;
}

/// The Stream Deck devices of a node, as one control surface plugin.
pub struct StreamDeck<B: Bus> {
    bus: B,
    /// The brightness every deck is given when it is opened, in per cent; none leaves it as it is.
    brightness: Option<u8>,
    decks: Vec<Deck<B::Link>>,
    host: Box<dyn HostEvents>,
    /// What could not be done with a device that was found, for the program's log.
    log: Vec<String>,
    /// The devices that are attached and gave trouble, so that each is said once and tried again later.
    troubled: Vec<Trouble>,
    /// Whether the first look is over; a deck found after it is worth a line in the log.
    started: bool,
    /// When the plugin last looked at what is attached.
    looked: Instant,
}

/// A device that could not be opened or was lost while it stayed attached.
struct Trouble {
    path: String,
    /// How often in a row.
    times: u32,
    /// How many looks to leave it alone.
    wait: u32,
    /// For how many looks in a row it has been open since.
    steady: u32,
}

/// How many looks fit in a number of seconds.
const fn looks(seconds: u64) -> u32 {
    (seconds * 1000 / LOOK.as_millis() as u64) as u32
}

/// How long a device is left alone after its first trouble; twice as long after each further one.
const FIRST_WAIT: u32 = looks(2);
/// The most a device that keeps giving trouble is left alone.
const PATIENCE: u32 = looks(30);
/// How long a device has to stay open for its trouble to be forgotten.
const STEADY: u32 = looks(1);
/// For a device that will not become usable while it is attached.
const NEVER: u32 = u32::MAX;

struct Deck<L: Link> {
    id: String,
    /// What the bus opened the device by; a device that is plugged in again has another.
    path: String,
    model: Model,
    link: L,
    keys: Keys,
}

impl<B: Bus> StreamDeck<B> {
    /// Opens every Stream Deck the bus sees and this plugin knows, and leaves their brightness as it is.
    pub fn new(bus: B, host: Box<dyn HostEvents>) -> Self {
        Self::with_brightness(bus, host, None)
    }

    /// As [`new`](Self::new), and sets the brightness of every deck it opens, now and later, in per cent. A
    /// deck keeps the brightness it was last given until it loses power or another program sets one: the
    /// protocol does not let a host read it, so the plugin cannot put the earlier one back when it ends. At 0
    /// a deck shows nothing, also not the logo it is handed back with.
    pub fn with_brightness(bus: B, host: Box<dyn HostEvents>, brightness: Option<u8>) -> Self {
        let mut plugin = Self {
            bus,
            brightness,
            decks: Vec::new(),
            host,
            log: Vec::new(),
            troubled: Vec::new(),
            started: false,
            looked: Instant::now(),
        };
        plugin.look();
        plugin.started = true;
        if plugin.decks.is_empty() {
            plugin.log.push("no Stream Deck is in use".into());
        }
        plugin
    }

    /// Looks at what is attached now: opens Stream Decks that are new, and forgets those that are no longer
    /// there. Returns whether the devices of the plugin changed. [`poll`](Self::poll) does this once in
    /// [`LOOK`]; a program need not call it.
    ///
    /// A device that could not be opened, or that was lost while the system still lists it, is tried again
    /// after 2, 4, 8 and 16 seconds and then every 30, so that a deck that needs a moment is found and one that
    /// is broken is not opened and drawn on at every look.
    pub fn look(&mut self) -> bool {
        // If the system cannot say what is attached, nothing is known to have changed.
        let Some(found) = self.bus.list() else {
            return false;
        };
        let listed = |path: &str| found.iter().any(|found| found.path == path);
        // Trouble is over when the device is pulled, and when it has stayed open for a while.
        let decks = &self.decks;
        self.troubled.retain_mut(|trouble| {
            let open = decks.iter().any(|deck| deck.path == trouble.path);
            trouble.steady = if open { trouble.steady + 1 } else { 0 };
            trouble.wait = trouble.wait.saturating_sub(1);
            listed(&trouble.path) && trouble.steady < STEADY
        });

        let gone: Vec<String> = self
            .decks
            .iter()
            .filter(|deck| !listed(&deck.path))
            .map(|deck| deck.id.clone())
            .collect();
        for id in &gone {
            self.decks.retain(|deck| deck.id != *id);
            self.log.push(format!("the Stream Deck '{id}' is gone"));
        }
        let mut changed = !gone.is_empty();

        for found in &found {
            let known = self.decks.iter().any(|deck| deck.path == found.path);
            let waiting = |trouble: &Trouble| trouble.path == found.path && trouble.wait > 0;
            if found.vendor != VENDOR || known || self.troubled.iter().any(waiting) {
                continue;
            }
            let Some(model) = Model::from_product(found.product) else {
                // The Mini and the first Stream Deck speak older protocols; Elgato also makes devices that
                // are not decks. Said, because a deck that stays on its logo needs a reason.
                if self.trouble(&found.path, Some(NEVER)) {
                    self.log.push(format!(
                        "the Elgato device with the product number {:#06x} is not a Stream Deck this plugin \
                         knows; the 15-key and the 32-key models are",
                        found.product
                    ));
                }
                continue;
            };
            match open(&mut self.bus, found, model) {
                Ok(deck) if self.decks.iter().any(|known| known.id == deck.id) => {
                    if self.trouble(&found.path, None) {
                        self.log.push(format!(
                            "two devices answer with the serial number '{}'; the second is not used",
                            deck.id
                        ));
                    }
                }
                // A deck that left and came back between two looks is opened at the next one: the host has
                // to hear that it was gone, or it would take the new device for the old one and draw nothing.
                Ok(deck) if gone.contains(&deck.id) => {}
                Ok(mut deck) => {
                    let dimmed = self
                        .brightness
                        .map(|percent| deck.link.send_feature(&brightness(percent)));
                    if dimmed == Some(Err(Lost)) {
                        // It may still take images: the two kinds of report go different ways.
                        self.log.push(format!(
                            "the Stream Deck '{}' did not take its brightness and keeps the one it had",
                            deck.id
                        ));
                    }
                    if self.started {
                        self.log
                            .push(format!("the Stream Deck '{}' is in use", deck.id));
                    }
                    self.decks.push(deck);
                    changed = true;
                }
                Err(problem) => {
                    if self.trouble(&found.path, None) {
                        self.log
                            .push(format!("a {} is not used: {problem}", model.name()));
                    }
                }
            }
        }
        changed
    }

    /// Notes that the device at a path gave trouble, and says whether that is new. The device is left alone
    /// for `wait` looks, or for twice as many as the last time, at most [`PATIENCE`].
    fn trouble(&mut self, path: &str, wait: Option<u32>) -> bool {
        match self
            .troubled
            .iter_mut()
            .find(|trouble| trouble.path == path)
        {
            Some(trouble) => {
                trouble.times += 1;
                let doubled = FIRST_WAIT.saturating_mul(1 << (trouble.times - 1).min(16));
                trouble.wait = wait.unwrap_or(doubled.min(PATIENCE));
                false
            }
            None => {
                self.troubled.push(Trouble {
                    path: path.into(),
                    times: 1,
                    wait: wait.unwrap_or(FIRST_WAIT),
                    steady: 0,
                });
                true
            }
        }
    }

    /// Reads the keys of every device and reports presses and releases to the host. A device that no longer
    /// answers is forgotten, one that was plugged in is opened, and the host is told that the devices changed.
    pub fn poll(&mut self) {
        self.poll_at(Instant::now());
    }

    /// As [`poll`](Self::poll), at a time the caller names, so that a test need not wait.
    pub fn poll_at(&mut self, now: Instant) {
        if now.saturating_duration_since(self.looked) >= LOOK {
            self.looked = now;
            if self.look() {
                self.host.devices_changed();
            }
        }
        let mut report = [0; INPUT_LENGTH];
        let mut lost = Vec::new();
        for deck in &mut self.decks {
            loop {
                match deck.link.read(&mut report) {
                    Ok(0) => break,
                    Ok(length) => {
                        let columns = deck.model.columns();
                        for change in deck.keys.update(&report[..length]) {
                            let (row, column) = (change.key / columns, change.key % columns);
                            if change.down {
                                self.host.key_down(deck.id.clone(), row, column);
                            } else {
                                self.host.key_up(deck.id.clone(), row, column);
                            }
                        }
                    }
                    Err(Lost) => {
                        lost.push(deck.id.clone());
                        break;
                    }
                }
            }
        }
        for id in lost {
            self.forget(&id);
        }
    }

    /// What went wrong with devices since the last call, for the program's log.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Drops a device that no longer answers. A key that was down is not reported as released: a release is
    /// what the host acts on, and pulling the cable is not a press.
    fn forget(&mut self, id: &str) {
        let Some(place) = self.decks.iter().position(|deck| deck.id == id) else {
            return;
        };
        let deck = self.decks.remove(place);
        // If the system still lists it, the next looks open it again, each time a little later.
        self.trouble(&deck.path, None);
        self.log.push(format!("the Stream Deck '{id}' is gone"));
        self.host.devices_changed();
    }

    fn deck(&mut self, id: &str) -> Result<&mut Deck<B::Link>, Error> {
        self.decks
            .iter_mut()
            .find(|deck| deck.id == id)
            .ok_or(Error::DeviceGone)
    }

    /// Sends reports to a device; if it does not take them, it is forgotten.
    fn send(&mut self, id: &str, reports: &[Vec<u8>]) -> Result<(), Error> {
        let deck = self.deck(id)?;
        if reports.iter().all(|report| deck.link.write(report).is_ok()) {
            Ok(())
        } else {
            self.forget(id);
            Err(Error::DeviceGone)
        }
    }
}

/// Opens a device and asks for its serial number, which names it.
fn open<B: Bus>(bus: &mut B, found: &Found, model: Model) -> Result<Deck<B::Link>, String> {
    let mut link = bus.open(found)?;
    let mut report = [0; FEATURE_LENGTH];
    let length = link
        .read_feature(SERIAL_REPORT, &mut report)
        .map_err(|Lost| "it does not give its serial number".to_owned())?;
    let serial =
        serial(&report[..length.min(FEATURE_LENGTH)]).ok_or("its serial number cannot be read")?;
    // The identifier is used as a key in configuration and in the API, which are lower case.
    let id = serial.to_ascii_lowercase();
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!(
            "its serial number '{serial}' is not letters and digits"
        ));
    }
    Ok(Deck {
        id,
        path: found.path.clone(),
        model,
        link,
        keys: Keys::new(model),
    })
}

impl<B: Bus> Surface for StreamDeck<B> {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        Ok(self
            .decks
            .iter()
            .map(|deck| Device {
                id: deck.id.clone(),
                name: deck.model.name().into(),
                keys: KeyGrid {
                    rows: deck.model.rows(),
                    columns: deck.model.columns(),
                    image_width: deck.model.image_size(),
                    image_height: deck.model.image_size(),
                },
            })
            .collect())
    }

    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        let model = self.deck(&device)?.model;
        let size = model.image_size();
        if row >= model.rows()
            || column >= model.columns()
            || (image.width, image.height) != (size, size)
        {
            return Err(Error::NotSupported);
        }
        let reports = model
            .key_image(row * model.columns() + column, &image.rgb)
            .map_err(|_| Error::NotSupported)?;
        self.send(&device, &reports)
    }

    fn clear(&mut self, device: String) -> Result<(), Error> {
        let model = self.deck(&device)?.model;
        let size = usize::from(model.image_size());
        let black = vec![0; size * size * 3];
        // One encoded image serves every key: only the key's number in the header differs.
        let mut reports = model
            .key_image(0, &black)
            .map_err(|_| Error::Other("a dark image cannot be encoded".into()))?;
        for key in 0..model.keys() {
            for report in &mut reports {
                report[2] = key;
            }
            self.send(&device, &reports)?;
        }
        Ok(())
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        let report = brightness(percent);
        if self.deck(&device)?.link.send_feature(&report).is_ok() {
            Ok(())
        } else {
            // Not taken for gone: a deck may refuse this and still take images, as when it is opened. If it
            // is gone, the next read or image says so.
            self.log.push(format!(
                "the Stream Deck '{device}' did not take its brightness and keeps the one it had"
            ));
            Err(Error::Other(
                "the device did not take the brightness".into(),
            ))
        }
    }
}

impl<B: Bus> Drop for StreamDeck<B> {
    /// Hands the devices back as Elgato asks: showing the logo, not the last screen of a program that is gone.
    fn drop(&mut self) {
        for deck in &mut self.decks {
            let _ = deck.link.send_feature(&show_logo());
        }
    }
}
