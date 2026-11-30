//! The HID protocol of Elgato Stream Deck devices: the portable part of the Stream Deck plugin (ADR 0003).
//!
//! This crate turns what a host wants from a device into the reports to send, and the reports a device sends
//! into key presses. It opens no device and knows no USB library: the same code serves a host that talks through
//! the operating system's HID layer and firmware that is a USB host itself (ADR 0002).
//!
//! It covers the protocol Elgato documents for the 15-key and the 32-key devices
//! (<https://docs.elgato.com/streamdeck/hid/>, read 2026-11-30). The Stream Deck Mini speaks an older protocol
//! and is not covered yet.
//!
//! Images are written as JPEG by the crate `jpeg-encoder`: this software is based in part on the work of the
//! Independent JPEG Group.
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003).

#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

/// The USB vendor identifier of Elgato.
pub const VENDOR: u16 = 0x0fd9;

/// The length of every output report; a shorter one is filled up with zeroes.
pub const OUTPUT_LENGTH: usize = 1024;
/// The most a device sends in one input report.
pub const INPUT_LENGTH: usize = 512;
/// The length of every feature report.
pub const FEATURE_LENGTH: usize = 32;

/// The feature report a host reads to learn the serial number of a device; see [`serial`].
pub const SERIAL_REPORT: u8 = 0x06;

/// Where the data of an image starts in an output report.
const IMAGE_HEADER: usize = 8;

/// The quality of the JPEG files sent to a device, out of 100. Tiles are small and carry text; at this quality
/// a tile of 96 pixels with an icon and a label fits in a few reports.
const QUALITY: u8 = 90;

/// A family of devices that share a key grid and a key size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Model {
    /// Fifteen keys in three rows: Stream Deck (2019), MK.2, MK.2 with scissor keys, and the 15-key module.
    Classic,
    /// Thirty-two keys in four rows: Stream Deck XL, XL (2022), and the 32-key module.
    Xl,
}

impl Model {
    /// The family of the device with this USB product identifier of [`VENDOR`], if this crate knows it.
    pub fn from_product(product: u16) -> Option<Self> {
        match product {
            0x006d | 0x0080 | 0x00a5 | 0x00b9 => Some(Self::Classic),
            0x006c | 0x008f | 0x00ba => Some(Self::Xl),
            _ => None,
        }
    }

    /// What people call a device of this family.
    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "Stream Deck",
            Self::Xl => "Stream Deck XL",
        }
    }

    pub fn rows(self) -> u8 {
        match self {
            Self::Classic => 3,
            Self::Xl => 4,
        }
    }

    pub fn columns(self) -> u8 {
        match self {
            Self::Classic => 5,
            Self::Xl => 8,
        }
    }

    /// How many keys the device has. Keys count from 0 along the rows from the top left.
    pub fn keys(self) -> u8 {
        self.rows() * self.columns()
    }

    /// The width and the height of a key's image in pixels.
    pub fn image_size(self) -> u16 {
        match self {
            Self::Classic => 72,
            Self::Xl => 96,
        }
    }

    /// The output reports that make a key show an image, to be sent in this order.
    ///
    /// `rgb` holds the image as a person sees it on the key: rows from the top, three bytes per pixel (red,
    /// green, blue), [`image_size`](Self::image_size) pixels each way.
    pub fn key_image(self, key: u8, rgb: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        let size = self.image_size();
        if key >= self.keys() {
            return Err(Error::NoSuchKey);
        }
        if rgb.len() != usize::from(size) * usize::from(size) * 3 {
            return Err(Error::WrongSize);
        }
        let mut file = Vec::new();
        let mut encoder = Encoder::new(&mut file, QUALITY);
        // Full colour resolution: tiles are small, and halved colour blurs the edges of text and icons.
        encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
        encoder
            .encode(&turned(rgb), size, size, ColorType::Rgb)
            .map_err(|_| Error::Encoding)?;
        self.image_reports(key, &file)
    }

    /// The output reports that make a key show an image that is a JPEG file already: of the size of the key
    /// and turned by 180°, as the device wants it. For a host that keeps encoded tiles, or encodes them with
    /// hardware.
    pub fn image_reports(self, key: u8, jpeg: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        if key >= self.keys() {
            return Err(Error::NoSuchKey);
        }
        if jpeg.is_empty() {
            return Err(Error::Encoding);
        }
        let chunks: Vec<&[u8]> = jpeg.chunks(OUTPUT_LENGTH - IMAGE_HEADER).collect();
        let last = chunks.len() - 1;
        Ok(chunks
            .iter()
            .enumerate()
            .map(|(number, chunk)| {
                let mut report = vec![0; OUTPUT_LENGTH];
                report[0] = 0x02;
                report[1] = 0x07;
                report[2] = key;
                report[3] = u8::from(number == last);
                // A chunk is shorter than a report and an image has far fewer than 65 536 chunks.
                report[4..6].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
                report[6..8].copy_from_slice(&(number as u16).to_le_bytes());
                report[IMAGE_HEADER..IMAGE_HEADER + chunk.len()].copy_from_slice(chunk);
                report
            })
            .collect())
    }

    /// The state of every key in an input report: one byte per key, 0 for a key that is up. Nothing if the
    /// report is not a report about the keys of a device of this family.
    pub fn key_states(self, report: &[u8]) -> Option<&[u8]> {
        let [0x01, 0x00, low, high, states @ ..] = report else {
            return None;
        };
        let count = usize::from(u16::from_le_bytes([*low, *high]));
        if count == usize::from(self.keys()) {
            states.get(..count)
        } else {
            None
        }
    }
}

/// The feature report that sets the brightness of the keys, in per cent; more than 100 is 100.
pub fn brightness(percent: u8) -> [u8; FEATURE_LENGTH] {
    let mut report = [0; FEATURE_LENGTH];
    report[..3].copy_from_slice(&[0x03, 0x08, percent.min(100)]);
    report
}

/// The feature report that makes the device show its logo, as it does before a host takes it. Elgato asks
/// hosts to send it before they let go of a device.
pub fn show_logo() -> [u8; FEATURE_LENGTH] {
    let mut report = [0; FEATURE_LENGTH];
    report[..2].copy_from_slice(&[0x03, 0x02]);
    report
}

/// The serial number in the device's answer to a read of the feature report [`SERIAL_REPORT`].
pub fn serial(report: &[u8]) -> Option<String> {
    let [SERIAL_REPORT, length, text @ ..] = report else {
        return None;
    };
    let text = text.get(..usize::from(*length)).unwrap_or(text);
    let text = text.split(|byte| *byte == 0).next()?;
    if text.is_empty() || !text.iter().all(u8::is_ascii_graphic) {
        return None;
    }
    Some(text.iter().map(|byte| char::from(*byte)).collect())
}

/// The image as the device wants it: turned by 180°.
fn turned(rgb: &[u8]) -> Vec<u8> {
    let (pixels, _) = rgb.as_chunks::<3>();
    pixels.iter().rev().flatten().copied().collect()
}

/// Which keys of a device are down, to tell presses and releases from the reports of the device, which each
/// give the state of every key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    model: Model,
    down: Vec<bool>,
}

/// A key went down or came up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub key: u8,
    pub down: bool,
}

impl Keys {
    /// The keys of a device of this family, all up.
    pub fn new(model: Model) -> Self {
        Self {
            model,
            down: vec![false; usize::from(model.keys())],
        }
    }

    /// Takes an input report as the device sent it and returns what changed, in the order of the keys. Nothing
    /// changes with a report that is not about the keys of this family (see [`Model::key_states`]).
    pub fn update(&mut self, report: &[u8]) -> Vec<Change> {
        match self.model.key_states(report) {
            Some(states) => self.set(states),
            None => Vec::new(),
        }
    }

    /// Takes the state of every key and returns what changed.
    fn set(&mut self, states: &[u8]) -> Vec<Change> {
        let mut changes = Vec::new();
        for (key, (was, state)) in self.down.iter_mut().zip(states).enumerate() {
            let down = *state != 0;
            if *was != down {
                *was = down;
                changes.push(Change {
                    key: key as u8,
                    down,
                });
            }
        }
        changes
    }

    /// Lets every key that is down come up, as when the device is unplugged with a finger on it.
    pub fn release(&mut self) -> Vec<Change> {
        self.set(&vec![0; self.down.len()])
    }
}

/// Why an image could not be turned into reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The device has no key with this number.
    NoSuchKey,
    /// The image is not of the size of the device's keys.
    WrongSize,
    /// The image could not be written as JPEG, or the JPEG file is empty.
    Encoding,
}

#[cfg(test)]
mod tests {
    use super::turned;

    #[test]
    fn an_image_is_turned_by_180_degrees() {
        // Two pixels by two: red, green / blue, white.
        let image = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        // White, blue / green, red.
        let expected = [255, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 0];
        assert_eq!(turned(&image), expected);
    }
}
