//! A control surface: keys with displays (`interface surface`).
//!
//! A device the surface does not have is answered with [`Error::DeviceGone`]; a key outside the grid and an
//! image that is not of the declared size with [`Error::NotSupported`]; so is a brightness, by a device that
//! has none to set. The surface suite of `jukelet-sdk`
//! checks these rules.

use crate::types::Error;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyGrid {
    pub rows: u8,
    pub columns: u8,
    /// The size of a key's image in pixels.
    pub image_width: u16,
    pub image_height: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub keys: KeyGrid,
}

/// Pixels from the core's renderer: rows from the top, three bytes per pixel (red, green, blue).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u16,
    pub height: u16,
    pub rgb: Vec<u8>,
}

pub trait Surface {
    fn devices(&mut self) -> Result<Vec<Device>, Error>;
    /// Rows and columns count from 0 at the top left.
    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error>;
    /// Makes every key dark.
    fn clear(&mut self, device: String) -> Result<(), Error>;
    /// Sets how bright the device is, in per cent of its brightest; the host sends no more than 100. A device
    /// whose brightness cannot be set answers [`Error::NotSupported`]. A device need not keep its brightness
    /// while it is away: the host sets it again when the device is back.
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error>;
}
