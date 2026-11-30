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
    FEATURE_LENGTH, INPUT_LENGTH, Keys, Model, SERIAL_REPORT, VENDOR, serial, show_logo,
};
use std::time::{Duration, Instant};

/// How often the plugin looks for devices that were plugged in. A surface is to show its screen within two
/// seconds of being plugged in (S-26); the rest of that time is for opening the device and drawing on it.
pub const LOOK: Duration = Duration::from_secs(1);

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

    /// The HID devices that are attached now.
    fn list(&mut self) -> Vec<Found>;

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
    decks: Vec<Deck<B::Link>>,
    host: Box<dyn HostEvents>,
    /// What could not be done with a device that was found, for the program's log.
    log: Vec<String>,
    /// The devices that are attached and cannot be used, by path, so that each is said once.
    unusable: Vec<String>,
    /// When the plugin last looked at what is attached.
    looked: Instant,
}

struct Deck<L: Link> {
    id: String,
    /// What the bus opened the device by; a device that is plugged in again has another.
    path: String,
    model: Model,
    link: L,
    keys: Keys,
}

impl<B: Bus> StreamDeck<B> {
    /// Opens every Stream Deck the bus sees and this plugin knows.
    pub fn new(bus: B, host: Box<dyn HostEvents>) -> Self {
        let mut plugin = Self {
            bus,
            decks: Vec::new(),
            host,
            log: Vec::new(),
            unusable: Vec::new(),
            looked: Instant::now(),
        };
        plugin.look();
        if plugin.decks.is_empty() {
            plugin.log.push("no Stream Deck is in use".into());
        }
        plugin
    }

    /// Looks at what is attached now: opens Stream Decks that are new, and forgets those that are no longer
    /// there. Returns whether the devices of the plugin changed. [`poll`](Self::poll) does this once in
    /// [`LOOK`]; a program need not call it.
    pub fn look(&mut self) -> bool {
        let found = self.bus.list();
        let listed = |path: &str| found.iter().any(|found| found.path == path);
        // What could not be used is said once, and again only if it is plugged in again.
        self.unusable.retain(|path| listed(path));
        let before = self.decks.len();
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
        let mut changed = self.decks.len() != before;

        for found in &found {
            let known = self.decks.iter().any(|deck| deck.path == found.path);
            if found.vendor != VENDOR || known || self.unusable.contains(&found.path) {
                continue;
            }
            let Some(model) = Model::from_product(found.product) else {
                // The Mini and the first Stream Deck speak older protocols; Elgato also makes devices that
                // are not decks. Said, because a deck that stays on its logo needs a reason.
                self.log.push(format!(
                    "the Elgato device with the product number {:#06x} is not a Stream Deck this plugin knows; \
                     the 15-key and the 32-key models are",
                    found.product
                ));
                self.unusable.push(found.path.clone());
                continue;
            };
            match open(&mut self.bus, found, model) {
                Ok(deck) if self.decks.iter().any(|known| known.id == deck.id) => {
                    self.log.push(format!(
                        "two devices answer with the serial number '{}'; the second is not used",
                        deck.id
                    ));
                    self.unusable.push(found.path.clone());
                }
                Ok(deck) => {
                    self.decks.push(deck);
                    changed = true;
                }
                Err(problem) => {
                    self.log
                        .push(format!("a {} is not used: {problem}", model.name()));
                    self.unusable.push(found.path.clone());
                }
            }
        }
        changed
    }

    /// Reads the keys of every device and reports presses and releases to the host. A device that no longer
    /// answers is forgotten, one that was plugged in is opened, and the host is told that the devices changed.
    pub fn poll(&mut self) {
        if self.looked.elapsed() >= LOOK {
            self.looked = Instant::now();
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
        let before = self.decks.len();
        self.decks.retain(|deck| deck.id != id);
        if self.decks.len() != before {
            self.log.push(format!("the Stream Deck '{id}' is gone"));
            self.host.devices_changed();
        }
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
}

impl<B: Bus> Drop for StreamDeck<B> {
    /// Hands the devices back as Elgato asks: showing the logo, not the last screen of a program that is gone.
    fn drop(&mut self) {
        for deck in &mut self.decks {
            let _ = deck.link.send_feature(&show_logo());
        }
    }
}
