//! The plugins this program is built with (ADR 0004): linked into the binary, and handed to the node by the
//! name a configuration calls them.

use jukelet_domain::id::Slug;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_host::server::Tick;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device as OutputDevice, Output, PlayRequest};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as SurfaceDevice, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::Error;
use jukelet_plugin_local_files::LocalFiles;
use jukelet_plugin_simulators::{SimulatedOutput, VirtualSurface};
use jukelet_plugin_streamdeck::StreamDeck;
use jukelet_plugin_streamdeck::hid::System;
use std::cell::RefCell;
use std::rc::Rc;

/// The linked plugins: `local-files`, `simulated-output`, `virtual-surface` and `streamdeck`.
#[derive(Default)]
pub struct Linked {
    /// The simulated outputs that were created, so that the program can let their time pass.
    simulated: RefCell<Vec<Rc<RefCell<SimulatedOutput>>>>,
    /// The Stream Deck plugins that were created, so that the program can have their keys read.
    decks: RefCell<Vec<Rc<RefCell<StreamDeck<System>>>>>,
}

impl Linked {
    /// What the program does each time the node wakes up: every simulated output takes one step of its
    /// transport, the keys of every Stream Deck are read, and what the plugins and the node logged is printed.
    pub fn ticker(&self) -> Tick {
        let outputs = self.simulated.borrow().clone();
        let decks = self.decks.borrow().clone();
        Box::new(move |node: &mut Node| {
            for output in &outputs {
                output.borrow_mut().tick();
            }
            for deck in &decks {
                let mut deck = deck.borrow_mut();
                deck.poll();
                for line in deck.take_log() {
                    eprintln!("jukeletd: {line}");
                }
            }
            for line in node.take_log() {
                eprintln!("jukeletd: {line}");
            }
        })
    }
}

impl Plugins for Linked {
    /// `local-files` with `settings: { roots: [<folder>] }`. One folder for now.
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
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

    /// `simulated-output`: one device, `browser`, that takes any HTTP stream, as a browser tab does.
    fn output(
        &self,
        plugin: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        match plugin.as_str() {
            "simulated-output" => {
                let accepts = AcceptedForms {
                    http_schemes: vec!["http".into(), "https".into()],
                    ..AcceptedForms::default()
                };
                let device = OutputDevice {
                    id: "browser".into(),
                    name: "Browser".into(),
                    accepts,
                };
                let output = Rc::new(RefCell::new(SimulatedOutput::new(vec![device], host)));
                self.simulated.borrow_mut().push(output.clone());
                Ok(Box::new(Shared(output)))
            }
            _ => Err("this program has no such output plugin".into()),
        }
    }

    /// `virtual-surface` with `settings: { rows, columns, size }`: one device, `deck`, with that key grid and
    /// square keys of `size` pixels. `streamdeck`: every Stream Deck attached to this machine, each
    /// named by its serial number in lower case; `settings: { brightness }` sets their brightness in per
    /// cent.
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
                let size = number("size", 512)? as u16;
                let keys = KeyGrid {
                    rows: number("rows", 16)? as u8,
                    columns: number("columns", 16)? as u8,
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
            // One instance has every deck of the machine. A second would open the same devices again, and
            // where the system allows that, every key would be pressed twice.
            "streamdeck" if !self.decks.borrow().is_empty() => Err(
                "'streamdeck' is every Stream Deck of this machine and can be a surface only once"
                    .into(),
            ),
            "streamdeck" => {
                let brightness = deck_settings(settings)?;
                let mut plugin = StreamDeck::with_brightness(System::new()?, host, brightness);
                for line in plugin.take_log() {
                    eprintln!("jukeletd: {line}");
                }
                let plugin = Rc::new(RefCell::new(plugin));
                self.decks.borrow_mut().push(plugin.clone());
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

/// The settings of a `streamdeck` surface: `brightness`, a whole number of per cent, or nothing. A setting the
/// plugin does not have is refused, as an unknown key is anywhere in a configuration: it never means less
/// than it says.
fn deck_settings(settings: &Settings) -> Result<Option<u8>, String> {
    if let Some(unknown) = settings.keys().find(|key| *key != "brightness") {
        return Err(format!(
            "'streamdeck' has no setting '{unknown}'; it has 'brightness'"
        ));
    }
    let Some(value) = settings.get("brightness") else {
        return Ok(None);
    };
    // 60 and 60.0 are the same number to the person who wrote it.
    let whole = value
        .as_f64()
        .filter(|number| number.fract() == 0.0 && (0.0..=100.0).contains(number));
    match whole {
        Some(percent) => Ok(Some(percent as u8)),
        None => {
            let found = match value {
                serde_json::Value::Null => "nothing".to_owned(),
                serde_json::Value::String(text) => format!("'{text}'"),
                other => other.to_string(),
            };
            Err(format!(
                "'brightness' is a whole number from 0 to 100; found {found}"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(value: serde_json::Value) -> Settings {
        value.as_object().expect("a map").clone()
    }

    #[test]
    fn the_settings_of_a_deck() {
        assert_eq!(deck_settings(&settings(json!({}))), Ok(None));
        assert_eq!(
            deck_settings(&settings(json!({ "brightness": 60 }))),
            Ok(Some(60))
        );
        assert_eq!(
            deck_settings(&settings(json!({ "brightness": 60.0 }))),
            Ok(Some(60))
        );
        assert_eq!(
            deck_settings(&settings(json!({ "brightness": 0 }))),
            Ok(Some(0))
        );
        let refused = |value| deck_settings(&settings(json!({ "brightness": value }))).unwrap_err();
        assert_eq!(
            refused(json!(140)),
            "'brightness' is a whole number from 0 to 100; found 140"
        );
        assert!(refused(json!(-1)).ends_with("found -1"));
        assert!(refused(json!(12.5)).ends_with("found 12.5"));
        assert!(refused(json!("dim")).ends_with("found 'dim'"));
        assert!(refused(json!(null)).ends_with("found nothing"));
        assert_eq!(
            deck_settings(&settings(json!({ "brightness": 60, "glow": 3 }))).unwrap_err(),
            "'streamdeck' has no setting 'glow'; it has 'brightness'"
        );
    }
}
