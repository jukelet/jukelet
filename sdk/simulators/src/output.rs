use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{
    Clip, Device, NowPlaying, Output, Overlay, PlayRequest, Position, Transport,
};
use jukelet_plugin_api::types::{Encoding, Error, PlayableForm};
use std::collections::VecDeque;

/// An output with devices that play nothing audible. Its transport moves one step per [`tick`](Self::tick),
/// so a test or a demo decides when time passes. A device that declares a volume keeps it, starting at
/// [`START_VOLUME`].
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
    /// The volume, in per cent.
    volume: u8,
    /// Whether the current request is paused.
    paused: bool,
    /// The clip the device plays over its request, with the reports still to come for it.
    clip: Option<(Clip, VecDeque<Transport>)>,
}

/// The volume of a simulated device when it is created, in per cent.
pub const START_VOLUME: u8 = 30;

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
                volume: START_VOLUME,
                paused: false,
                clip: None,
            })
            .collect();
        Self { devices, host }
    }

    /// Lets time pass: every device with a report still to come makes its next one. Returns whether any did.
    pub fn tick(&mut self) -> bool {
        let mut reported = false;
        for simulated in &mut self.devices {
            if let (Some(play), Some(state)) = (simulated.current, simulated.pending.pop_front()) {
                let device = simulated.device.id.clone();
                self.host.transport_changed(device.clone(), play, state);
                // Time does not pass on a simulated device by itself: it is where it was asked to start when it begins
                // to play, and moves only as a test says ([`SimulatedOutput::report_position`]).
                if state == Transport::Playing {
                    let start = Position {
                        elapsed_ms: simulated.taken.as_ref().map_or(0, |taken| taken.start_ms),
                        duration_ms: None,
                    };
                    self.host.position_changed(device, play, start);
                }
                reported = true;
            }
            if let Some((clip, pending)) = &mut simulated.clip
                && let Some(state) = pending.pop_front()
            {
                (self.host).transport_changed(simulated.device.id.clone(), clip.play, state);
                reported = true;
            }
        }
        reported
    }

    /// The clip the device plays over its request with [`Output::announce`], if it plays one.
    pub fn clip(&self, device: &str) -> Option<&Clip> {
        let simulated = (self.devices.iter()).find(|simulated| simulated.device.id == device)?;
        simulated.clip.as_ref().map(|(clip, _)| clip)
    }

    /// The clip the device plays over its request comes to its end, and is reported stopped; what the device plays
    /// goes on.
    pub fn finish_clip(&mut self, device: &str) -> Result<(), Error> {
        let simulated = self.find(device)?;
        if let Some((clip, _)) = simulated.clip.take() {
            (self.host).transport_changed(device.into(), clip.play, Transport::Stopped);
        }
        Ok(())
    }

    /// The request the device has now, and whether it plays: it reported playing and is not paused. Nothing for a
    /// device without a request.
    pub fn current(&self, device: &str) -> Option<(u64, bool)> {
        let simulated = (self.devices.iter()).find(|simulated| simulated.device.id == device)?;
        let play = simulated.current?;
        Some((play, simulated.pending.is_empty() && !simulated.paused))
    }

    /// The last request the device took, also after it ended; nothing for a device that never played.
    pub fn taken(&self, device: &str) -> Option<&PlayRequest> {
        let simulated = self
            .devices
            .iter()
            .find(|simulated| simulated.device.id == device)?;
        simulated.taken.as_ref()
    }

    /// Someone else plays something on the device, as another app does on a network speaker: Jukelet's request is
    /// over and reported as stopped, and what the other plays is not Jukelet's, so nothing is reported of it. The
    /// simulator does not model what the other plays: afterwards the device is silent, as after
    /// [`finish`](Self::finish), and a pause answers `not-playable`, where a real speaker would pause the other's
    /// sound.
    pub fn take_over(&mut self, device: &str) -> Result<(), Error> {
        self.stop(device.into())
    }

    /// The device says how far its current request has played, as a speaker does now and then; nothing happens on a
    /// device that plays nothing.
    pub fn report_position(&mut self, device: &str, elapsed_ms: u64, duration_ms: Option<u64>) {
        let Ok(simulated) = self.find(device) else {
            return;
        };
        let Some(play) = simulated.current else {
            return;
        };
        let position = Position {
            elapsed_ms,
            duration_ms,
        };
        self.host.position_changed(device.into(), play, position);
    }

    /// The device says what it plays within its current request, as a speaker does of the song a radio station names
    /// in its stream; nothing happens on a device that plays nothing.
    pub fn report_metadata(&mut self, device: &str, metadata: NowPlaying) {
        let Ok(simulated) = self.find(device) else {
            return;
        };
        let Some(play) = simulated.current else {
            return;
        };
        self.host.metadata_changed(device.into(), play, metadata);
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

/// Whether the device takes the form: by its kind, and for a stream or a file also by its encoding, as far as
/// that is known.
fn accepts(device: &Device, form: &PlayableForm) -> bool {
    let accepts = &device.accepts;
    let plays = |encoding: &Encoding| {
        let listed = |known: &Option<String>, list: &[String]| {
            known.as_ref().is_none_or(|known| list.contains(known))
        };
        listed(&encoding.container, &accepts.containers) && listed(&encoding.codec, &accepts.codecs)
    };
    match form {
        PlayableForm::ServiceUri(uri) => accepts.services.contains(&uri.service),
        PlayableForm::HttpStream(stream) => {
            let fetched = accepts.http_schemes.iter().any(|scheme| {
                stream
                    .url
                    .strip_prefix(scheme.as_str())
                    .is_some_and(|rest| rest.starts_with("://"))
            });
            fetched && plays(&stream.encoding)
        }
        PlayableForm::LocalFile(file) => accepts.local_files && plays(&file.encoding),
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

    /// The request is taken at once; `transitioning` and `playing`, with the position at the start, follow on
    /// the next two ticks. What played before is reported as stopped first.
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        if !accepts(&simulated.device, &request.form) {
            return Err(Error::NotSupported);
        }
        let replaced = simulated.current.replace(request.play);
        simulated.taken = Some(request);
        simulated.pending = VecDeque::from([Transport::Transitioning, Transport::Playing]);
        simulated.paused = false;
        if let Some(replaced) = replaced {
            self.host
                .transport_changed(device, replaced, Transport::Stopped);
        }
        Ok(())
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        simulated.pending.clear();
        let clip = simulated.clip.take();
        if let Some(play) = simulated.current.take() {
            (self.host).transport_changed(device.clone(), play, Transport::Stopped);
        }
        // A stop ends a clip played over the request as well.
        if let Some((clip, _)) = clip {
            (self.host).transport_changed(device, clip.play, Transport::Stopped);
        }
        Ok(())
    }

    /// Pauses at once and reports it; a request still starting has nothing to pause.
    fn pause(&mut self, device: String) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        let (Some(play), false, true) = (
            simulated.current,
            simulated.paused,
            simulated.pending.is_empty(),
        ) else {
            return Err(Error::NotPlayable("nothing plays".into()));
        };
        simulated.paused = true;
        simulated.pending.clear();
        self.host.transport_changed(device, play, Transport::Paused);
        Ok(())
    }

    /// Goes on at once and reports it.
    fn resume(&mut self, device: String) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        let (Some(play), true) = (simulated.current, simulated.paused) else {
            return Err(Error::NotPlayable("nothing is paused".into()));
        };
        simulated.paused = false;
        self.host
            .transport_changed(device, play, Transport::Playing);
        Ok(())
    }

    /// Takes the clip at once if the device declared the strategy and accepts the form; `playing` follows on the next
    /// tick, and `stopped` when the test says that it is over ([`finish_clip`](Self::finish_clip)). A clip it played
    /// before is reported stopped first.
    fn announce(&mut self, device: String, clip: Clip, strategy: Overlay) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        let declared = match strategy {
            Overlay::NativeOverlay => simulated.device.announce.native_overlay,
            Overlay::Duck => simulated.device.announce.duck,
        };
        if !declared || !accepts(&simulated.device, &clip.form) {
            return Err(Error::NotSupported);
        }
        let replaced = simulated
            .clip
            .replace((clip, VecDeque::from([Transport::Playing])));
        if let Some((replaced, _)) = replaced {
            (self.host).transport_changed(device, replaced.play, Transport::Stopped);
        }
        Ok(())
    }

    fn volume(&mut self, device: String) -> Result<u8, Error> {
        let simulated = self.find(&device)?;
        match simulated.device.volume {
            true => Ok(simulated.volume),
            false => Err(Error::NotSupported),
        }
    }

    /// The volume is taken at once and reported.
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        let simulated = self.find(&device)?;
        if !simulated.device.volume {
            return Err(Error::NotSupported);
        }
        simulated.volume = percent.min(100);
        let volume = simulated.volume;
        self.host.volume_changed(device, volume);
        Ok(())
    }
}
