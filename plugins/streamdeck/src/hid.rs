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
        // device that is missing from a list for unplugged.
        #[cfg(target_os = "linux")]
        {
            hidraw::list(std::path::Path::new("/sys/class/hidraw"), VENDOR)
        }
        // hidapi empties its list before it fills it, so one that failed halfway is no list either.
        #[cfg(not(target_os = "linux"))]
        {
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

/// The HID devices of a Linux machine, read from the kernel's class folder `/sys/class/hidraw`.
///
/// hidapi lists them by walking every device under `/sys/devices` at each call, a cost that grows with all the
/// devices of the machine and that the plugin would pay once in [`LOOK`](crate::LOOK). The class folder has an entry
/// for each HID device only, which says its device file, and through the HID device it belongs to its vendor and
/// product, the files hidapi reads them from.
#[cfg(any(target_os = "linux", test))]
mod hidraw {
    use crate::Found;
    use std::io::ErrorKind;
    use std::path::Path;

    /// The devices of `vendor` in the class folder `class`, sorted by the names of their device files, so that a
    /// list does not change while the devices do not.
    ///
    /// A folder that is not there is a machine with no HID device yet, so an empty list; a folder that cannot be
    /// read is no list. A device that goes away while it is read, or whose entry does not say what it is, is left
    /// out, as hidapi leaves it out.
    pub fn list(class: &Path, vendor: u16) -> Option<Vec<Found>> {
        let entries = match std::fs::read_dir(class) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Some(Vec::new()),
            Err(_) => return None,
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.ok()?.path();
            let Some((its_vendor, product)) = identity(&entry) else {
                continue;
            };
            if its_vendor != vendor {
                continue;
            }
            if let Some(path) = device_file(&entry) {
                found.push(Found {
                    path,
                    vendor,
                    product,
                });
            }
        }
        found.sort_by(|one, other| one.path.cmp(&other.path));
        Some(found)
    }

    /// The device file of an entry: its `DEVNAME` under `/dev`, where udev makes it.
    fn device_file(entry: &Path) -> Option<String> {
        let event = std::fs::read_to_string(entry.join("uevent")).ok()?;
        Some(format!("/dev/{}", value(&event, "DEVNAME")?))
    }

    /// The vendor and product of the HID device an entry belongs to: its `HID_ID`, the bus, the vendor and the
    /// product in hexadecimal, as `0003:00000FD9:0000008F`.
    fn identity(entry: &Path) -> Option<(u16, u16)> {
        let event = std::fs::read_to_string(entry.join("device").join("uevent")).ok()?;
        let mut parts = value(&event, "HID_ID")?.split(':');
        let _bus = parts.next()?;
        let mut number = || u16::try_from(u32::from_str_radix(parts.next()?, 16).ok()?).ok();
        Some((number()?, number()?))
    }

    /// The value of `key` in the lines `KEY=value` of a device's event file.
    fn value<'a>(event: &'a str, key: &str) -> Option<&'a str> {
        event
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .filter(|value| !value.is_empty())
    }

    #[cfg(test)]
    mod tests {
        use super::list;
        use crate::Found;
        use std::path::{Path, PathBuf};

        /// A class folder of its own for a test, empty.
        fn class(test: &str) -> PathBuf {
            let folder =
                std::env::temp_dir().join(format!("jukelet-hidraw-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).expect("the folder can be made");
            folder
        }

        /// An entry `name` of `class`, as the kernel writes it; `hid` is the event file of its HID device.
        fn entry(class: &Path, name: &str, hid: &str) {
            let device = class.join(name).join("device");
            std::fs::create_dir_all(&device).expect("the entry can be made");
            let own = format!("MAJOR=241\nMINOR=0\nDEVNAME={name}\n");
            std::fs::write(class.join(name).join("uevent"), own)
                .expect("its event file can be written");
            std::fs::write(device.join("uevent"), hid)
                .expect("its device's event file can be written");
        }

        const DECK: &str =
            "DRIVER=hid-generic\nHID_ID=0003:00000FD9:0000008F\nHID_NAME=Elgato Stream Deck XL\n";

        #[test]
        fn the_devices_of_the_vendor_are_listed_by_their_device_files() {
            let folder = class("vendor");
            entry(&folder, "hidraw2", DECK);
            entry(
                &folder,
                "hidraw0",
                "HID_ID=0003:0000046D:0000C52B\nHID_NAME=Keyboard\n",
            );
            entry(&folder, "hidraw1", "HID_ID=0003:00000FD9:00000080\n");

            let found = list(&folder, 0x0fd9);

            let deck = |path: &str, product| Found {
                path: path.to_owned(),
                vendor: 0x0fd9,
                product,
            };
            assert_eq!(
                found,
                Some(vec![
                    deck("/dev/hidraw1", 0x0080),
                    deck("/dev/hidraw2", 0x008f)
                ])
            );
            std::fs::remove_dir_all(folder).expect("the folder can be removed");
        }

        #[test]
        fn an_entry_that_does_not_say_what_it_is_is_left_out() {
            let folder = class("unsaid");
            entry(
                &folder,
                "hidraw0",
                "DRIVER=hid-generic\nHID_NAME=Elgato Stream Deck XL\n",
            );
            entry(&folder, "hidraw1", "HID_ID=0003:00000FD9\n");
            entry(&folder, "hidraw2", DECK);
            std::fs::create_dir_all(folder.join("hidraw3"))
                .expect("an entry going away can be made");

            let found = list(&folder, 0x0fd9);

            assert_eq!(found.map(|found| found.len()), Some(1));
            std::fs::remove_dir_all(folder).expect("the folder can be removed");
        }

        #[test]
        fn a_machine_without_the_class_folder_has_no_device() {
            let folder = class("absent").join("hidraw");

            assert_eq!(list(&folder, 0x0fd9), Some(Vec::new()));
        }
    }
}
