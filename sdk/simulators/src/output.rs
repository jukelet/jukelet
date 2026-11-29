use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{Device, Output, PlayRequest, Transport};
use jukelet_plugin_api::types::{Error, PlayableForm};
use std::collections::VecDeque;

/// An output with devices that play nothing audible. Its transport moves one step per [`tick`](Self::tick),
/// so a test or a demo decides when time passes.
pub struct SimulatedOutput {
    devices: Vec<Simulated>,
    host: Box<dyn HostEvents>,
}

struct Simulated {
    device: Device,
    /// The request the device plays or is starting.
    current: Option<u64>,
    /// The last request the device took, for tests that ask what it was handed.
    taken: Option<PlayRequest>,
    /// The reports still to come for the current request.
    pending: VecDeque<Transport>,
}

impl SimulatedOutput {
    /// An output with these devices, each accepting what it declares. Identifiers must be distinct.
    pub fn new(devices: Vec<Device>, host: Box<dyn HostEvents>) -> Self {
        let devices = devices
            .into_iter()
            .map(|device| Simulated {
                device,
                current: None,
                taken: None,
                pending: VecDeque::new(),
            })
            .collect();
        Self { devices, host }
    }

    /// Lets time pass: every device with a report still to come makes its next one. Returns whether any did.
    pub fn tick(&mut self) -> bool {
        let mut reported = false;
        for simulated in &mut self.devices {
            if let (Some(play), Some(state)) = (simulated.current, simulated.pending.pop_front()) {
                self.host
                    .transport_changed(simulated.device.id.clone(), play, state);
                reported = true;
            }
        }
        reported
    }

    /// The last request the device took, also after it ended; nothing for a device that never played.
    pub fn taken(&self, device: &str) -> Option<&PlayRequest> {
        let simulated = self
            .devices
            .iter()
            .find(|simulated| simulated.device.id == device)?;
        simulated.taken.as_ref()
    }

    /// The item on the device comes to its end, as a file does.
    pub fn finish(&mut self, device: &str) -> Result<(), Error> {
        self.stop(device.into())
    }

    fn find(&mut self, device: &str) -> Result<&mut Simulated, Error> {
        self.devices
            .iter_mut()
            .find(|simulated| simulated.device.id == device)
            .ok_or(Error::DeviceGone)
    }
}

fn accepts(device: &Device, form: &PlayableForm) -> bool {
    let accepts = &device.accepts;
    match form {
        PlayableForm::ServiceUri(uri) => accepts.services.contains(&uri.service),
        PlayableForm::HttpStream(stream) => accepts.http_schemes.iter().any(|scheme| {
            stream
                .url
                .strip_prefix(scheme.as_str())
                .is_some_and(|rest| rest.starts_with("://"))
        }),
        PlayableForm::LocalFile(_) => accepts.local_files,
    }
}

impl Output for SimulatedOutput {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        Ok(self
            .devices
            .iter()
            .map(|simulated| simulated.device.clone())
            .collect())
    }

    /// The request is taken at once; `transitioning` and `playing` follow on the next two ticks. What played
    /// before is reported as stopped first.
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        if !accepts(&simulated.device, &request.form) {
            return Err(Error::NotSupported);
        }
        let replaced = simulated.current.replace(request.play);
        simulated.taken = Some(request);
        simulated.pending = VecDeque::from([Transport::Transitioning, Transport::Playing]);
        if let Some(replaced) = replaced {
            self.host
                .transport_changed(device, replaced, Transport::Stopped);
        }
        Ok(())
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        simulated.pending.clear();
        if let Some(play) = simulated.current.take() {
            self.host
                .transport_changed(device, play, Transport::Stopped);
        }
        Ok(())
    }
}
