use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::surface::{Device, Image, Surface};
use jukelet_plugin_api::types::Error;

/// A control surface that exists in memory: it keeps the image of every key and is pressed by a script, or by
/// a person through whatever shows those images, such as a browser.
pub struct VirtualSurface {
    devices: Vec<Virtual>,
    host: Box<dyn HostEvents>,
}

struct Virtual {
    device: Device,
    /// The image of each key, along the rows from the top left; nothing for a dark key.
    keys: Vec<Option<Image>>,
    /// How many images the device has been sent.
    received: usize,
    /// Whether the device is plugged in. One that is not is not listed and takes nothing.
    attached: bool,
    /// How bright the device is, in per cent.
    brightness: u8,
}

impl VirtualSurface {
    /// A surface with these devices: any grid, any key size. Identifiers must be distinct.
    pub fn new(devices: Vec<Device>, host: Box<dyn HostEvents>) -> Self {
        let devices = devices
            .into_iter()
            .map(|device| Virtual {
                keys: vec![None; usize::from(device.keys.rows) * usize::from(device.keys.columns)],
                device,
                received: 0,
                attached: true,
                brightness: 100,
            })
            .collect();
        Self { devices, host }
    }

    /// Presses and releases a key, as a finger would.
    pub fn press(&mut self, device: &str, row: u8, column: u8) -> Result<(), Error> {
        self.hold(device, row, column)?;
        self.release(device, row, column)
    }

    /// Presses a key and keeps it down, as a finger that holds it, until [`release`](Self::release).
    pub fn hold(&mut self, device: &str, row: u8, column: u8) -> Result<(), Error> {
        let known = self.find(device)?;
        index(&known.device, row, column)?;
        self.host.key_down(device.into(), row, column);
        Ok(())
    }

    /// Lets a key come up.
    pub fn release(&mut self, device: &str, row: u8, column: u8) -> Result<(), Error> {
        let known = self.find(device)?;
        index(&known.device, row, column)?;
        self.host.key_up(device.into(), row, column);
        Ok(())
    }

    /// Pulls the cable of a device: it is no longer listed, it takes no image, and the host is told that the
    /// devices changed. Nothing happens if it is not plugged in.
    pub fn unplug(&mut self, device: &str) {
        self.attach(device, false);
    }

    /// Plugs a device in again, with every key dark as a device that just got power, and tells the host.
    /// Nothing happens if it is plugged in already.
    pub fn plug(&mut self, device: &str) {
        self.attach(device, true);
    }

    fn attach(&mut self, device: &str, attached: bool) {
        let known = self.devices.iter_mut();
        let Some(known) = known.into_iter().find(|known| known.device.id == device) else {
            return;
        };
        if known.attached != attached {
            known.attached = attached;
            known.keys.fill(None);
            self.host.devices_changed();
        }
    }

    /// What a key shows now; nothing if it is dark or does not exist.
    pub fn image(&self, device: &str, row: u8, column: u8) -> Option<&Image> {
        let known = self
            .devices
            .iter()
            .find(|known| known.device.id == device)?;
        known
            .keys
            .get(index(&known.device, row, column).ok()?)?
            .as_ref()
    }

    /// How bright a device is, in per cent: 100 until it is told otherwise. Nothing for a device that does not
    /// exist.
    pub fn brightness(&self, device: &str) -> Option<u8> {
        self.devices
            .iter()
            .find(|known| known.device.id == device)
            .map(|known| known.brightness)
    }

    /// How many images the device has been sent since it was created.
    pub fn received(&self, device: &str) -> usize {
        self.devices
            .iter()
            .find(|known| known.device.id == device)
            .map_or(0, |known| known.received)
    }

    fn find(&mut self, device: &str) -> Result<&mut Virtual, Error> {
        self.devices
            .iter_mut()
            .find(|known| known.device.id == device && known.attached)
            .ok_or(Error::DeviceGone)
    }
}

/// The place of a key in the device's list of keys.
fn index(device: &Device, row: u8, column: u8) -> Result<usize, Error> {
    if row < device.keys.rows && column < device.keys.columns {
        Ok(usize::from(row) * usize::from(device.keys.columns) + usize::from(column))
    } else {
        Err(Error::NotSupported)
    }
}

impl Surface for VirtualSurface {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        Ok(self
            .devices
            .iter()
            .filter(|known| known.attached)
            .map(|known| known.device.clone())
            .collect())
    }

    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        let known = self.find(&device)?;
        let key = index(&known.device, row, column)?;
        let keys = known.device.keys;
        let bytes = usize::from(image.width) * usize::from(image.height) * 3;
        if (image.width, image.height) != (keys.image_width, keys.image_height)
            || image.rgb.len() != bytes
        {
            return Err(Error::NotSupported);
        }
        known.keys[key] = Some(image);
        known.received += 1;
        Ok(())
    }

    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.find(&device)?.keys.fill(None);
        Ok(())
    }

    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.find(&device)?.brightness = percent.min(100);
        Ok(())
    }
}
