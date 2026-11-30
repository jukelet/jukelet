//! The system's HID layer as a [`Bus`], through the library hidapi.

use crate::{Bus, Found, Link, Lost};
use hidapi::{HidApi, HidDevice};
use jukelet_plugin_streamdeck_protocol::VENDOR;
use std::ffi::CString;

/// The HID devices of this machine.
pub struct System {
    api: HidApi,
}

impl System {
    /// Connects to the system's HID layer; the error says why that failed.
    pub fn new() -> Result<Self, String> {
        HidApi::new()
            .map(|api| Self { api })
            .map_err(|error| format!("the HID devices of this machine cannot be listed: {error}"))
    }
}

impl Bus for System {
    type Link = Device;

    fn list(&mut self) -> Option<Vec<Found>> {
        // Only Elgato's devices are asked for. A list that could not be made is no list: the plugin takes a
        // device that is missing from a list for unplugged, and hidapi empties its list before it fills it.
        self.api.reset_devices().ok()?;
        self.api.add_devices(VENDOR, 0).ok()?;
        let found = self.api.device_list().filter_map(|device| {
            Some(Found {
                path: device.path().to_str().ok()?.to_owned(),
                vendor: device.vendor_id(),
                product: device.product_id(),
            })
        });
        Some(found.collect())
    }

    fn open(&mut self, found: &Found) -> Result<Device, String> {
        let path = CString::new(found.path.as_str()).map_err(|error| error.to_string())?;
        let device = self.api.open_path(&path).map_err(|error| {
            format!("it cannot be opened ({error}); another program may hold it")
        })?;
        device
            .set_blocking_mode(false)
            .map_err(|error| format!("it cannot be read without waiting: {error}"))?;
        Ok(Device(device))
    }
}

/// An open HID device.
pub struct Device(HidDevice);

impl Link for Device {
    fn write(&mut self, report: &[u8]) -> Result<(), Lost> {
        match self.0.write(report) {
            Ok(written) if written == report.len() => Ok(()),
            _ => Err(Lost),
        }
    }

    fn send_feature(&mut self, report: &[u8]) -> Result<(), Lost> {
        self.0.send_feature_report(report).map_err(|_| Lost)
    }

    fn read_feature(&mut self, number: u8, report: &mut [u8]) -> Result<usize, Lost> {
        let first = report.first_mut().ok_or(Lost)?;
        *first = number;
        self.0.get_feature_report(report).map_err(|_| Lost)
    }

    fn read(&mut self, report: &mut [u8]) -> Result<usize, Lost> {
        self.0.read(report).map_err(|_| Lost)
    }
}
