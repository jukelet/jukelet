//! The plugin on a scripted bus: the contract suite for surfaces, and what the plugin does with devices that
//! are not decks, that do not open, and that are unplugged.

use jukelet_plugin_api::surface::{Device, Image, Surface};
use jukelet_plugin_api::types::Error;
use jukelet_plugin_streamdeck::{Bus, Found, Link, Lost, StreamDeck};
use jukelet_sdk::{Recorder, Reported, surface};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

const ELGATO: u16 = 0x0fd9;
const XL: u16 = 0x008f;
const MK2: u16 = 0x0080;
const MINI: u16 = 0x0063;

/// A device on the scripted bus, shared between the bus, the link the plugin holds, and the test.
#[derive(Default)]
struct Fake {
    serial: String,
    keys: usize,
    /// Whether another program holds the device.
    held: bool,
    unplugged: bool,
    /// The input reports the device has ready.
    ready: VecDeque<Vec<u8>>,
    /// The output reports it was sent.
    written: Vec<Vec<u8>>,
    /// The feature reports it was sent.
    features: Vec<Vec<u8>>,
}

type Shared = Rc<RefCell<Fake>>;

fn fake(serial: &str, keys: usize) -> Shared {
    Rc::new(RefCell::new(Fake {
        serial: serial.into(),
        keys,
        ..Fake::default()
    }))
}

/// Makes the device report its keys with these ones down.
fn keys_down(device: &Shared, down: &[usize]) {
    let mut device = device.borrow_mut();
    let mut report = vec![0; 512];
    report[..4].copy_from_slice(&[0x01, 0x00, device.keys as u8, 0x00]);
    for key in down {
        report[4 + key] = 1;
    }
    device.ready.push_back(report);
}

struct Script(Vec<(u16, u16, Shared)>);

impl Bus for Script {
    type Link = Wire;

    fn list(&mut self) -> Vec<Found> {
        let found = |(number, (vendor, product, _)): (usize, &(u16, u16, Shared))| Found {
            path: number.to_string(),
            vendor: *vendor,
            product: *product,
        };
        self.0.iter().enumerate().map(found).collect()
    }

    fn open(&mut self, found: &Found) -> Result<Wire, String> {
        let (_, _, device) = &self.0[found.path.parse::<usize>().unwrap()];
        if device.borrow().held {
            Err("it cannot be opened".into())
        } else {
            Ok(Wire(device.clone()))
        }
    }
}

/// The plugin's end of a device.
struct Wire(Shared);

impl Link for Wire {
    fn write(&mut self, report: &[u8]) -> Result<(), Lost> {
        let mut device = self.0.borrow_mut();
        if device.unplugged {
            return Err(Lost);
        }
        device.written.push(report.to_vec());
        Ok(())
    }

    fn send_feature(&mut self, report: &[u8]) -> Result<(), Lost> {
        let mut device = self.0.borrow_mut();
        if device.unplugged {
            return Err(Lost);
        }
        device.features.push(report.to_vec());
        Ok(())
    }

    fn read_feature(&mut self, number: u8, report: &mut [u8]) -> Result<usize, Lost> {
        let device = self.0.borrow();
        if device.unplugged || number != 0x06 {
            return Err(Lost);
        }
        report.fill(0);
        report[0] = number;
        report[1] = device.serial.len() as u8;
        report[2..2 + device.serial.len()].copy_from_slice(device.serial.as_bytes());
        Ok(report.len())
    }

    fn read(&mut self, report: &mut [u8]) -> Result<usize, Lost> {
        let mut device = self.0.borrow_mut();
        if device.unplugged {
            return Err(Lost);
        }
        match device.ready.pop_front() {
            Some(ready) => {
                report[..ready.len()].copy_from_slice(&ready);
                Ok(ready.len())
            }
            None => Ok(0),
        }
    }
}

fn image(size: u16) -> Image {
    Image {
        width: size,
        height: size,
        rgb: vec![0x40; usize::from(size) * usize::from(size) * 3],
    }
}

struct Harness {
    plugin: StreamDeck<Script>,
    host: Recorder,
    devices: Vec<(String, Shared)>,
}

impl surface::Harness for Harness {
    fn surface(&mut self) -> &mut dyn Surface {
        &mut self.plugin
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.plugin.poll();
        self.host.take()
    }

    fn press(&mut self, device: &Device, row: u8, column: u8) -> bool {
        let (_, fake) = self
            .devices
            .iter()
            .find(|(id, _)| *id == device.id)
            .expect("a device of the script");
        let key = usize::from(row) * usize::from(device.keys.columns) + usize::from(column);
        keys_down(fake, &[key]);
        keys_down(fake, &[]);
        true
    }
}

#[test]
fn the_plugin_keeps_the_contract_of_a_surface() {
    let (xl, mk2) = (fake("A00XX00000TEST", 32), fake("CL00X0X00000", 15));
    let host = Recorder::new();
    let bus = Script(vec![(ELGATO, XL, xl.clone()), (ELGATO, MK2, mk2.clone())]);
    let mut harness = Harness {
        plugin: StreamDeck::new(bus, Box::new(host.clone())),
        host,
        devices: vec![("a00xx00000test".into(), xl), ("cl00x0x00000".into(), mk2)],
    };
    surface::check(&mut harness);
    assert_eq!(harness.plugin.take_log(), Vec::<String>::new());
}

#[test]
fn devices_are_named_by_serial_number_and_described_by_model() {
    let host = Recorder::new();
    let bus = Script(vec![
        (ELGATO, XL, fake("A00XX00000TEST", 32)),
        (ELGATO, MK2, fake("CL00X0X00000", 15)),
    ]);
    let mut plugin = StreamDeck::new(bus, Box::new(host));
    let devices = plugin.devices().unwrap();
    let described: Vec<_> = devices
        .iter()
        .map(|device| {
            (
                device.id.as_str(),
                device.name.as_str(),
                device.keys.rows,
                device.keys.columns,
                device.keys.image_width,
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            ("a00xx00000test", "Stream Deck XL", 4, 8, 96),
            ("cl00x0x00000", "Stream Deck", 3, 5, 72)
        ]
    );
}

#[test]
fn what_is_not_a_known_deck_or_does_not_open_is_left_alone() {
    let (keyboard, mini, held, twin) = (
        fake("KEYBOARD", 0),
        fake("BL00X0X00000", 6),
        fake("A00XX00000HELD", 32),
        fake("A00XX00000TEST", 32),
    );
    held.borrow_mut().held = true;
    let bus = Script(vec![
        (0x05ac, XL, keyboard.clone()),
        (ELGATO, MINI, mini.clone()),
        (ELGATO, XL, held),
        (ELGATO, XL, fake("A00XX00000TEST", 32)),
        (ELGATO, XL, twin),
        (ELGATO, XL, fake("not a serial!", 32)),
    ]);
    let mut plugin = StreamDeck::new(bus, Box::new(Recorder::new()));

    let ids: Vec<String> = plugin
        .devices()
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, ["a00xx00000test"]);
    assert_eq!(
        plugin.take_log(),
        [
            "the Elgato device with the product number 0x0063 is not a Stream Deck this plugin knows; the \
             15-key and the 32-key models are",
            "a Stream Deck XL is not used: it cannot be opened",
            "two devices answer with the serial number 'a00xx00000test'; the second is not used",
            "a Stream Deck XL is not used: its serial number cannot be read",
        ]
    );
    assert_eq!(plugin.take_log(), Vec::<String>::new(), "said once");
}

#[test]
fn a_plugin_without_a_deck_says_so() {
    let bus = Script(vec![(0x05ac, XL, fake("KEYBOARD", 0))]);
    let mut plugin = StreamDeck::new(bus, Box::new(Recorder::new()));
    assert_eq!(plugin.devices().unwrap(), []);
    assert_eq!(plugin.take_log(), ["no Stream Deck is in use"]);
}

#[test]
fn an_image_goes_to_its_key_and_clear_darkens_every_key() {
    let xl = fake("A00XX00000TEST", 32);
    let bus = Script(vec![(ELGATO, XL, xl.clone())]);
    let mut plugin = StreamDeck::new(bus, Box::new(Recorder::new()));
    let id = String::from("a00xx00000test");

    plugin.set_key_image(id.clone(), 3, 7, image(96)).unwrap();
    {
        let device = xl.borrow();
        let last = device.written.last().unwrap();
        assert_eq!(last.len(), 1024);
        assert_eq!(last[..4], [0x02, 0x07, 31, 1], "the last key, last report");
    }

    xl.borrow_mut().written.clear();
    plugin.clear(id).unwrap();
    let keys: Vec<u8> = xl.borrow().written.iter().map(|report| report[2]).collect();
    assert_eq!(keys, (0..32).collect::<Vec<u8>>(), "one report per key");
}

#[test]
fn an_unplugged_device_is_forgotten_and_its_held_key_is_not_a_press() {
    let (xl, mk2) = (fake("A00XX00000TEST", 32), fake("CL00X0X00000", 15));
    let host = Recorder::new();
    let bus = Script(vec![(ELGATO, XL, xl.clone()), (ELGATO, MK2, mk2.clone())]);
    let mut plugin = StreamDeck::new(bus, Box::new(host.clone()));
    let id = String::from("a00xx00000test");

    // A finger is on a key when the cable is pulled.
    keys_down(&xl, &[5]);
    plugin.poll();
    assert_eq!(
        host.take(),
        [Reported::KeyDown {
            device: id.clone(),
            row: 0,
            column: 5
        }]
    );
    xl.borrow_mut().unplugged = true;
    plugin.poll();
    assert_eq!(
        host.take(),
        [Reported::DevicesChanged],
        "no release: the host acts on releases"
    );
    assert_eq!(plugin.devices().unwrap().len(), 1, "the other deck stays");
    assert_eq!(
        plugin.set_key_image(id.clone(), 0, 0, image(96)),
        Err(Error::DeviceGone)
    );
    assert_eq!(
        plugin.take_log(),
        ["the Stream Deck 'a00xx00000test' is gone"]
    );

    // Found gone while it is drawn on, too.
    mk2.borrow_mut().unplugged = true;
    assert_eq!(
        plugin.set_key_image("cl00x0x00000".into(), 0, 0, image(72)),
        Err(Error::DeviceGone)
    );
    assert_eq!(host.take(), [Reported::DevicesChanged]);
    assert_eq!(plugin.devices().unwrap(), []);
    plugin.poll();
    assert_eq!(host.take(), [], "told once");
}

#[test]
fn a_device_gets_its_logo_back_when_the_plugin_ends() {
    let xl = fake("A00XX00000TEST", 32);
    let bus = Script(vec![(ELGATO, XL, xl.clone())]);
    drop(StreamDeck::new(bus, Box::new(Recorder::new())));
    let device = xl.borrow();
    assert_eq!(device.features.len(), 1);
    assert_eq!(device.features[0][..2], [0x03, 0x02]);
}
