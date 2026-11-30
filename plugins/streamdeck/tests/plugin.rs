//! The plugin on a scripted bus: the contract suite for surfaces, and what the plugin does with devices that
//! are not decks, that do not open, and that are unplugged.

use jukelet_plugin_api::surface::{Device, Image, Surface};
use jukelet_plugin_api::types::Error;
use jukelet_plugin_streamdeck::{Bus, Found, LOOK, Link, Lost, StreamDeck};
use jukelet_sdk::{Recorder, Reported, surface};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Instant;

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
    /// Whether the device refuses feature reports while it takes the others.
    deaf_to_features: bool,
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

/// What is attached to the scripted bus: a path, the vendor, the product, and the device. A test keeps a clone
/// and plugs devices in and out.
#[derive(Clone, Default)]
struct Script(Rc<RefCell<Vec<Attached>>>, Rc<RefCell<Switches>>);

/// What a test does to the bus itself and reads from it.
#[derive(Default)]
struct Switches {
    /// Whether the system cannot say what is attached.
    silent: bool,
    /// How often a device was opened.
    opened: usize,
}

/// A path, the vendor, the product, and the device.
type Attached = (String, u16, u16, Shared);

impl Script {
    /// A bus with these devices, at the paths "0", "1", …
    fn with(devices: Vec<(u16, u16, Shared)>) -> Self {
        let script = Self::default();
        for (number, (vendor, product, device)) in devices.into_iter().enumerate() {
            script.plug(&number.to_string(), vendor, product, device);
        }
        script
    }

    fn plug(&self, path: &str, vendor: u16, product: u16, device: Shared) {
        self.0
            .borrow_mut()
            .push((path.into(), vendor, product, device));
    }

    /// Pulls the cable: the device stops answering and the bus no longer lists it.
    fn unplug(&self, path: &str) {
        let mut attached = self.0.borrow_mut();
        for (_, _, _, device) in attached.iter().filter(|(at, ..)| at == path) {
            device.borrow_mut().unplugged = true;
        }
        attached.retain(|(at, ..)| at != path);
    }
}

impl Bus for Script {
    type Link = Wire;

    fn list(&mut self) -> Option<Vec<Found>> {
        if self.1.borrow().silent {
            return None;
        }
        let found = |(path, vendor, product, _): &Attached| Found {
            path: path.clone(),
            vendor: *vendor,
            product: *product,
        };
        Some(self.0.borrow().iter().map(found).collect())
    }

    fn open(&mut self, found: &Found) -> Result<Wire, String> {
        let attached = self.0.borrow();
        let (.., device) = attached
            .iter()
            .find(|(path, ..)| *path == found.path)
            .ok_or("it is not there")?;
        if device.borrow().held {
            Err("it cannot be opened".into())
        } else {
            self.1.borrow_mut().opened += 1;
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
        if device.unplugged || device.deaf_to_features {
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
    let bus = Script::with(vec![(ELGATO, XL, xl.clone()), (ELGATO, MK2, mk2.clone())]);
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
    let bus = Script::with(vec![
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
    let bus = Script::with(vec![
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
    let bus = Script::with(vec![(0x05ac, XL, fake("KEYBOARD", 0))]);
    let mut plugin = StreamDeck::new(bus, Box::new(Recorder::new()));
    assert_eq!(plugin.devices().unwrap(), []);
    assert_eq!(plugin.take_log(), ["no Stream Deck is in use"]);
}

#[test]
fn an_image_goes_to_its_key_and_clear_darkens_every_key() {
    let xl = fake("A00XX00000TEST", 32);
    let bus = Script::with(vec![(ELGATO, XL, xl.clone())]);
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
    let bus = Script::with(vec![(ELGATO, XL, xl.clone()), (ELGATO, MK2, mk2.clone())]);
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
    let bus = Script::with(vec![(ELGATO, XL, xl.clone())]);
    drop(StreamDeck::new(bus, Box::new(Recorder::new())));
    let device = xl.borrow();
    assert_eq!(device.features.len(), 1);
    assert_eq!(device.features[0][..2], [0x03, 0x02]);
}

#[test]
fn a_deck_that_is_plugged_in_is_found_at_the_next_look() {
    let host = Recorder::new();
    let bus = Script::default();
    let mut plugin = StreamDeck::new(bus.clone(), Box::new(host.clone()));
    assert_eq!(plugin.take_log(), ["no Stream Deck is in use"]);
    assert!(!plugin.look(), "nothing is attached");

    bus.plug("usb-1", ELGATO, XL, fake("A00XX00000TEST", 32));
    assert!(plugin.look());
    assert!(!plugin.look(), "found once");
    let ids: Vec<String> = plugin
        .devices()
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, ["a00xx00000test"]);
    plugin
        .set_key_image("a00xx00000test".into(), 0, 0, image(96))
        .unwrap();
    assert_eq!(
        plugin.take_log(),
        ["the Stream Deck 'a00xx00000test' is in use"],
        "the log's last word was that none is"
    );
    assert_eq!(host.take(), [], "the one who looks tells the host");
}

#[test]
fn a_deck_that_comes_back_is_the_same_surface_and_its_keys_start_up() {
    let host = Recorder::new();
    let first = fake("A00XX00000TEST", 32);
    let bus = Script::with(vec![(ELGATO, XL, first.clone())]);
    let mut plugin = StreamDeck::new(bus.clone(), Box::new(host.clone()));
    let id = String::from("a00xx00000test");

    keys_down(&first, &[5]);
    plugin.poll();
    host.take();
    bus.unplug("0");
    assert!(plugin.look(), "its absence is seen without reading it");
    assert_eq!(plugin.devices().unwrap(), []);
    assert_eq!(
        plugin.take_log(),
        ["the Stream Deck 'a00xx00000test' is gone"]
    );

    // The same deck at another place on the bus.
    let again = fake("A00XX00000TEST", 32);
    bus.plug("usb-7", ELGATO, XL, again.clone());
    assert!(plugin.look());
    assert_eq!(plugin.devices().unwrap()[0].id, id);
    assert_eq!(
        plugin.take_log(),
        ["the Stream Deck 'a00xx00000test' is in use"]
    );

    // The key that was down when the cable was pulled is up now: its release is not owed.
    keys_down(&again, &[]);
    keys_down(&again, &[5]);
    plugin.poll();
    assert_eq!(
        host.take(),
        [Reported::KeyDown {
            device: id,
            row: 0,
            column: 5
        }]
    );
}

#[test]
fn a_deck_that_failed_once_is_opened_again_a_little_later() {
    let host = Recorder::new();
    let xl = fake("A00XX00000TEST", 32);
    let bus = Script::with(vec![(ELGATO, XL, xl.clone())]);
    let mut plugin = StreamDeck::new(bus, Box::new(host.clone()));

    // One write fails although the device stays attached: the machine slept, the cable flickered.
    xl.borrow_mut().unplugged = true;
    assert_eq!(
        plugin.set_key_image("a00xx00000test".into(), 0, 0, image(96)),
        Err(Error::DeviceGone)
    );
    assert_eq!(host.take(), [Reported::DevicesChanged]);
    xl.borrow_mut().unplugged = false;

    let looks = (1..=20).find(|_| plugin.look());
    assert_eq!(
        looks,
        Some(8),
        "left alone for two seconds, then opened again"
    );
    assert_eq!(plugin.devices().unwrap().len(), 1);
    assert_eq!(
        plugin.take_log(),
        [
            "the Stream Deck 'a00xx00000test' is gone",
            "the Stream Deck 'a00xx00000test' is in use"
        ]
    );
}

#[test]
fn a_deck_that_keeps_failing_is_opened_less_and_less_often() {
    let host = Recorder::new();
    let xl = fake("A00XX00000TEST", 32);
    let bus = Script::with(vec![(ELGATO, XL, xl.clone())]);
    let mut plugin = StreamDeck::new(bus.clone(), Box::new(host));
    let id = String::from("a00xx00000test");

    // It opens and gives its serial number, and every image after that fails: a broken cable or hub.
    let mut opened_at = Vec::new();
    for look in 1..=500 {
        xl.borrow_mut().unplugged = true;
        let _ = plugin.set_key_image(id.clone(), 0, 0, image(96));
        xl.borrow_mut().unplugged = false;
        let before = bus.1.borrow().opened;
        plugin.look();
        if bus.1.borrow().opened != before {
            opened_at.push(look);
        }
    }
    // After 2, 4, 8 and 16 seconds, and then every 30: four looks to the second.
    assert_eq!(opened_at, [8, 24, 56, 120, 240, 360, 480]);

    // Once it has stayed open for a second, the trouble is forgotten: the next one waits two seconds again.
    assert!((0..=120).any(|_| plugin.look()), "it is opened in the end");
    for _ in 0..4 {
        plugin.look();
    }
    xl.borrow_mut().unplugged = true;
    let _ = plugin.set_key_image(id.clone(), 0, 0, image(96));
    xl.borrow_mut().unplugged = false;
    assert_eq!((1..=200).find(|_| plugin.look()), Some(8));
}

#[test]
fn a_bus_that_cannot_list_its_devices_changes_nothing() {
    let host = Recorder::new();
    let bus = Script::with(vec![(ELGATO, XL, fake("A00XX00000TEST", 32))]);
    let mut plugin = StreamDeck::new(bus.clone(), Box::new(host.clone()));

    bus.1.borrow_mut().silent = true;
    assert!(!plugin.look());
    assert_eq!(plugin.devices().unwrap().len(), 1, "the deck is kept");
    plugin
        .set_key_image("a00xx00000test".into(), 0, 0, image(96))
        .unwrap();
    assert_eq!(plugin.take_log(), Vec::<String>::new());
    assert_eq!(host.take(), []);
}

#[test]
fn a_deck_that_left_and_came_back_between_two_looks_is_gone_for_one_look() {
    let bus = Script::with(vec![(ELGATO, XL, fake("A00XX00000TEST", 32))]);
    let mut plugin = StreamDeck::new(bus.clone(), Box::new(Recorder::new()));

    // The machine slept: the same deck is at another path when the plugin next looks.
    bus.unplug("0");
    bus.plug("usb-7", ELGATO, XL, fake("A00XX00000TEST", 32));
    assert!(plugin.look());
    assert_eq!(
        plugin.devices().unwrap(),
        [],
        "the host has to see it gone, or it would not draw on the new one"
    );
    assert!(plugin.look());
    assert_eq!(plugin.devices().unwrap().len(), 1);
}

#[test]
fn what_cannot_be_used_is_said_once_and_tried_again() {
    let held = fake("A00XX00000HELD", 32);
    held.borrow_mut().held = true;
    let bus = Script::with(vec![(ELGATO, MINI, fake("BL00X0X00000", 6))]);
    bus.plug("held", ELGATO, XL, held.clone());
    let mut plugin = StreamDeck::new(bus.clone(), Box::new(Recorder::new()));
    assert_eq!(
        plugin.take_log().len(),
        3,
        "the Mini, the held one, no deck"
    );

    for _ in 0..10 {
        assert!(!plugin.look());
    }
    assert_eq!(plugin.take_log(), Vec::<String>::new(), "not again");

    // The other program lets go: the deck is found without being plugged in again.
    held.borrow_mut().held = false;
    let found = (0..=120).any(|_| plugin.look());
    assert!(found, "within the plugin's patience");
    assert_eq!(
        plugin.take_log(),
        ["the Stream Deck 'a00xx00000held' is in use"]
    );

    // A Mini that is plugged in again is said again.
    bus.unplug("0");
    plugin.look();
    bus.plug("0", ELGATO, MINI, fake("BL00X0X00000", 6));
    plugin.look();
    assert_eq!(plugin.take_log().len(), 1);
}

#[test]
fn reading_the_keys_also_looks_for_devices_once_in_a_while() {
    let before = Instant::now();
    let host = Recorder::new();
    let bus = Script::default();
    let mut plugin = StreamDeck::new(bus.clone(), Box::new(host.clone()));
    bus.plug("usb-1", ELGATO, XL, fake("A00XX00000TEST", 32));

    plugin.poll_at(before);
    assert_eq!(host.take(), [], "it has just looked");
    plugin.poll_at(before + LOOK * 3);
    assert_eq!(host.take(), [Reported::DevicesChanged]);
    assert_eq!(plugin.devices().unwrap().len(), 1);
    plugin.poll_at(before + LOOK * 3 + LOOK / 2);
    assert_eq!(host.take(), [], "not before the next look is due");
}

#[test]
fn every_deck_that_is_opened_is_given_the_brightness() {
    let (first, later) = (fake("A00XX00000TEST", 32), fake("CL00X0X00000", 15));
    let bus = Script::with(vec![(ELGATO, XL, first.clone())]);
    let host = Box::new(Recorder::new());
    let mut plugin = StreamDeck::with_brightness(bus.clone(), host, Some(40));
    assert_eq!(first.borrow().features.len(), 1);
    assert_eq!(first.borrow().features[0][..3], [0x03, 0x08, 40]);

    // One that is plugged in later, too; the first is not told again.
    bus.plug("usb-2", ELGATO, MK2, later.clone());
    plugin.look();
    assert_eq!(later.borrow().features[0][..3], [0x03, 0x08, 40]);
    assert_eq!(first.borrow().features.len(), 1);

    // Without a brightness a deck is left as it is.
    let untouched = fake("A00XX00000ASIS", 32);
    let bus = Script::with(vec![(ELGATO, XL, untouched.clone())]);
    let plugin = StreamDeck::new(bus, Box::new(Recorder::new()));
    assert_eq!(untouched.borrow().features, Vec::<Vec<u8>>::new());
    drop(plugin);
}

#[test]
fn a_deck_that_does_not_take_its_brightness_is_used_and_the_log_says_so() {
    let xl = fake("A00XX00000TEST", 32);
    xl.borrow_mut().deaf_to_features = true;
    let bus = Script::with(vec![(ELGATO, XL, xl.clone())]);
    let mut plugin = StreamDeck::with_brightness(bus, Box::new(Recorder::new()), Some(40));
    assert_eq!(plugin.devices().unwrap().len(), 1);
    plugin
        .set_key_image("a00xx00000test".into(), 0, 0, image(96))
        .unwrap();
    assert_eq!(
        plugin.take_log(),
        ["the Stream Deck 'a00xx00000test' did not take its brightness and keeps the one it had"]
    );
}

#[test]
fn the_host_sets_the_brightness_of_a_deck() {
    let xl = fake("A00XX00000TEST", 32);
    let host = Recorder::new();
    let bus = Script::with(vec![(ELGATO, XL, xl.clone())]);
    let mut plugin = StreamDeck::new(bus, Box::new(host.clone()));
    let id = String::from("a00xx00000test");

    plugin.set_brightness(id.clone(), 15).unwrap();
    assert_eq!(xl.borrow().features.last().unwrap()[..3], [0x03, 0x08, 15]);

    // A deck that does not take it is told apart from one that is gone: it may still take images.
    xl.borrow_mut().deaf_to_features = true;
    assert!(matches!(
        plugin.set_brightness(id.clone(), 80),
        Err(Error::Other(_))
    ));
    assert_eq!(host.take(), [], "the devices did not change");
    plugin.set_key_image(id.clone(), 0, 0, image(96)).unwrap();
    assert_eq!(
        plugin.take_log(),
        ["the Stream Deck 'a00xx00000test' did not take its brightness and keeps the one it had"]
    );
    assert_eq!(
        plugin.set_brightness("nobody".into(), 80),
        Err(Error::DeviceGone)
    );
}
