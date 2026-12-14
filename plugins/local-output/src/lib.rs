//! The node's own audio output (F-OUT-4, ADR 0030): local files and plain HTTP streams played on the machine's
//! default sound device.
//!
//! [`LocalOutput`] is an output plugin with one device, `speaker`. It decodes and plays on threads of its own, so
//! that a call from the host never waits for a file, the network or the sound device: the program calls
//! [`LocalOutput::poll`] regularly, on the thread it calls the plugin on, and that is when what played reaches the
//! host. The device is there once the machine's sound device could be opened.
//!
//! Sound is decoded by Symphonia through rodio, which also mixes and resamples it for the device (cpal). A radio
//! station's ICY metadata is taken out of its stream and reported as what plays.
//!
//! The device declares `duck` (ADR 0021): a clip of an announcement plays on a second channel of the same mixer, at the
//! device's volume, while what plays is lowered and goes on; it is raised again when the clip is over. The clip is no
//! louder than the device was, so it stays within the station's ceiling as far as the volume does. It declares
//! `pause-resume` and `when-silent` too, for content that must not be overlaid.

pub mod decode;
pub mod http;
pub mod player;
mod settings;

pub use settings::{SETTINGS_SCHEMA, SettingsDocument};

use decode::{Chunk, Origin};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{
    AcceptedForms, AnnounceStrategies, Clip, Device, Output, Overlay, PlayRequest, Transport,
};
use jukelet_plugin_api::types::{Encoding, Error, PlayableForm};
use player::{Command, Player, Report, Speaker};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The identifier of the one device.
pub const DEVICE: &str = "speaker";

/// What the one device is called while the output has it.
pub const DEVICE_NAME: &str = "Audio output";

/// The name the system gives the machine's default sound device, or none while it has none: for a program that shows
/// a household the device before it has an instance of the plugin. The device is not opened, so what plays on it is
/// not disturbed. On Linux, ALSA's `default` is a virtual device that is there with no sound card at all, so the
/// machine has a device only where the kernel lists a card, and it is named by the first card the kernel lists.
pub fn default_device() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        first_card(&std::fs::read_to_string("/proc/asound/cards").ok()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let device = rodio::cpal::default_host().default_output_device()?;
        Some(match device.description() {
            Ok(description) => description.to_string(),
            Err(_) => String::new(),
        })
    }
}

/// The name of the first sound card in the kernel's list of them, as `/proc/asound/cards` writes it: a line
/// ` 0 [Id             ]: driver - Name` for each card, and `--- no soundcards ---` without one. A card without a
/// name is named by its identifier.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn first_card(cards: &str) -> Option<String> {
    cards.lines().find_map(|line| {
        let line = line.trim_start();
        let (number, rest) = line.split_once(' ')?;
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let (id, rest) = rest.trim_start().strip_prefix('[')?.split_once("]:")?;
        let name = rest.split_once(" - ").map_or("", |(_, name)| name.trim());
        Some(match name.is_empty() {
            true => id.trim().to_owned(),
            false => name.to_owned(),
        })
    })
}

/// The volume the output starts at, in per cent, unless the settings name another.
pub const START_VOLUME: u8 = 30;

/// The containers and codecs the output decodes.
pub const CONTAINERS: [&str; 6] = ["adts", "flac", "mp3", "mp4", "ogg", "wav"];
pub const CODECS: [&str; 5] = ["aac", "flac", "mp3", "pcm", "vorbis"];

/// How often the plugin tries again to open a sound device that could not be opened.
const OPEN_AGAIN: Duration = Duration::from_secs(10);

/// How often the player turns while it plays, and while it does not.
const TURN: Duration = Duration::from_millis(20);
const IDLE: Duration = Duration::from_millis(500);

fn accepted() -> AcceptedForms {
    let words = |list: &[&str]| list.iter().map(|word| String::from(*word)).collect();
    AcceptedForms {
        services: Vec::new(),
        http_schemes: vec!["http".into()],
        local_files: true,
        containers: words(&CONTAINERS),
        codecs: words(&CODECS),
        own_accounts: Vec::new(),
    }
}

fn plays(encoding: &Encoding) -> bool {
    let listed = |word: &Option<String>, list: &[&str]| {
        word.as_deref().is_none_or(|word| list.contains(&word))
    };
    listed(&encoding.container, &CONTAINERS) && listed(&encoding.codec, &CODECS)
}

/// What reaches the plugin from its player.
enum Event {
    /// The sound device is open, or could not be opened and why.
    Ready(Result<(), String>),
    Report(Report),
}

/// How the player runs: on a thread with the machine's sound device, or, in tests, when the plugin is polled.
trait Runner {
    fn send(&mut self, command: Command);
    fn take(&mut self, now: Instant) -> Vec<Event>;
}

/// The player on a thread of its own, with the machine's default sound device.
struct Thread {
    commands: Sender<Command>,
    events: Receiver<Event>,
}

impl Thread {
    fn start(volume: u8) -> Self {
        let (commands, inbox) = mpsc::channel();
        let (outbox, events) = mpsc::channel();
        std::thread::spawn(move || {
            // The volume outlives a device that breaks and is opened again.
            let mut volume = volume;
            loop {
                // The sound device belongs to this thread: some systems do not let it move between threads.
                let device = loop {
                    match Rodio::open() {
                        Ok(device) => break device,
                        Err(reason) => {
                            if outbox.send(Event::Ready(Err(reason))).is_err() {
                                return;
                            }
                            // Until the device is tried again, a request is answered as one that could not start,
                            // and a volume is kept for when it opens.
                            let again = Instant::now() + OPEN_AGAIN;
                            loop {
                                let left = again.saturating_duration_since(Instant::now());
                                if left.is_zero() {
                                    break;
                                }
                                let answer = match inbox.recv_timeout(left) {
                                    Ok(Command::Play { play, .. }) => vec![
                                        Report::Log("there is no sound device to play on".into()),
                                        Report::Transport {
                                            play,
                                            state: jukelet_plugin_api::output::Transport::Stopped,
                                        },
                                    ],
                                    Ok(Command::Announce { play, .. }) => vec![
                                        Report::Log(
                                            "there is no sound device to announce on".into(),
                                        ),
                                        Report::Clip {
                                            play,
                                            state: jukelet_plugin_api::output::Transport::Stopped,
                                        },
                                    ],
                                    Ok(Command::SetVolume(percent)) => {
                                        volume = percent;
                                        vec![Report::Volume(percent)]
                                    }
                                    Ok(Command::Stop | Command::Pause | Command::Resume)
                                    | Err(RecvTimeoutError::Timeout) => vec![],
                                    Err(RecvTimeoutError::Disconnected) => return,
                                };
                                for report in answer {
                                    if outbox.send(Event::Report(report)).is_err() {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                };
                if outbox.send(Event::Ready(Ok(()))).is_err() {
                    return;
                }
                let mut player = Player::new(Box::new(device), volume);
                let broken = loop {
                    let wait = if player.busy() { TURN } else { IDLE };
                    match inbox.recv_timeout(wait) {
                        Ok(command) => player.handle(command),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    let broken = player.turn(Instant::now());
                    for report in player.take_reports() {
                        if outbox.send(Event::Report(report)).is_err() {
                            return;
                        }
                    }
                    if let Some(reason) = broken {
                        break reason;
                    }
                };
                volume = player.volume();
                // The device is gone until it opens again.
                if outbox
                    .send(Event::Ready(Err(format!(
                        "the sound device failed: {broken}"
                    ))))
                    .is_err()
                {
                    return;
                }
            }
        });
        Self { commands, events }
    }
}

impl Runner for Thread {
    fn send(&mut self, command: Command) {
        // The thread ends only with the plugin.
        let _ = self.commands.send(command);
    }

    fn take(&mut self, _: Instant) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

/// The player on a speaker of the caller's, turned when the plugin is polled.
struct Inline {
    player: Player,
    ready: bool,
}

impl Runner for Inline {
    fn send(&mut self, command: Command) {
        self.player.handle(command);
    }

    fn take(&mut self, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        if !std::mem::replace(&mut self.ready, true) {
            events.push(Event::Ready(Ok(())));
        }
        if let Some(reason) = self.player.turn(now) {
            events.extend(self.player.take_reports().into_iter().map(Event::Report));
            events.push(Event::Ready(Err(format!(
                "the sound device failed: {reason}"
            ))));
            return events;
        }
        events.extend(self.player.take_reports().into_iter().map(Event::Report));
        events
    }
}

/// A channel of the mixer: a player and the queue that feeds it.
type Channel = (rodio::Player, Arc<rodio::queue::SourcesQueueInput>);

/// The machine's default sound device, through rodio.
struct Rodio {
    sink: rodio::MixerDeviceSink,
    playing: Option<Channel>,
    amplitude: f32,
    /// The second channel, for a clip over what plays.
    clip: Option<Channel>,
    clip_amplitude: f32,
    /// How much of the clip the device has taken, in picoseconds.
    clip_taken: Arc<AtomicU64>,
    /// How much sound of the item the device has taken, in picoseconds: only what was appended, not the silence the
    /// queue plays while it waits for the decoder. Picoseconds, so that what a sample lasts rounds off too little to
    /// matter over hours.
    taken: Arc<AtomicU64>,
    /// Why the device failed, as its error callback said.
    failed: Arc<Mutex<Option<String>>>,
}

impl Rodio {
    fn open() -> Result<Self, String> {
        let failed = Arc::new(Mutex::new(None));
        let said = failed.clone();
        let mut sink = rodio::DeviceSinkBuilder::from_default_device()
            .map_err(|error| format!("there is no sound device: {error}"))?
            // Only a device that is gone ends what plays; cpal recovers from the rest by itself, as from an underrun or
            // a change of the default route.
            .with_error_callback(move |error: rodio::CpalError| {
                let fatal = matches!(
                    error.kind(),
                    rodio::CpalErrorKind::DeviceNotAvailable
                        | rodio::CpalErrorKind::StreamInvalidated
                        | rodio::CpalErrorKind::HostUnavailable
                );
                if fatal && let Ok(mut said) = said.lock() {
                    said.get_or_insert_with(|| error.to_string());
                }
            })
            .open_stream()
            .map_err(|error| format!("the sound device could not be opened: {error}"))?;
        sink.log_on_drop(false);
        Ok(Self {
            sink,
            playing: None,
            amplitude: 1.0,
            clip: None,
            clip_amplitude: 1.0,
            clip_taken: Arc::new(AtomicU64::new(0)),
            taken: Arc::new(AtomicU64::new(0)),
            failed,
        })
    }
}

/// A chunk that counts what of it the device has taken.
struct Counted {
    samples: std::vec::IntoIter<rodio::Sample>,
    channels: rodio::ChannelCount,
    rate: rodio::SampleRate,
    /// Picoseconds a sample lasts.
    each: u64,
    taken: Arc<AtomicU64>,
}

impl Iterator for Counted {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<rodio::Sample> {
        let sample = self.samples.next()?;
        self.taken.fetch_add(self.each, Ordering::Relaxed);
        Some(sample)
    }
}

impl rodio::Source for Counted {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.samples.len())
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Rodio {
    /// A new channel on the mixer at `amplitude`, which plays silence while its decoder is behind, rather than ending.
    fn channel(&self, amplitude: f32) -> Channel {
        let player = rodio::Player::connect_new(self.sink.mixer());
        player.set_volume(amplitude);
        let (input, output) = rodio::queue::queue(true);
        player.append(output);
        (player, input)
    }
}

/// Appends a chunk to a channel, counting into `taken` what of it the device takes.
fn feed(channel: &Option<Channel>, chunk: Chunk, taken: &Arc<AtomicU64>) {
    if let Some((_, input)) = channel {
        let per_second = u64::from(chunk.rate.get()) * u64::from(chunk.channels.get());
        input.append(Counted {
            samples: chunk.samples.into_iter(),
            channels: chunk.channels,
            rate: chunk.rate,
            each: 1_000_000_000_000 / per_second.max(1),
            taken: taken.clone(),
        });
    }
}

fn heard(taken: &AtomicU64) -> Duration {
    Duration::from_nanos(taken.load(Ordering::Relaxed) / 1000)
}

impl Speaker for Rodio {
    fn begin(&mut self) {
        self.silence();
        self.taken.store(0, Ordering::Relaxed);
        self.playing = Some(self.channel(self.amplitude));
    }

    fn append(&mut self, chunk: Chunk) {
        feed(&self.playing, chunk, &self.taken);
    }

    fn heard(&self) -> Duration {
        heard(&self.taken)
    }

    fn set_amplitude(&mut self, amplitude: f32) {
        self.amplitude = amplitude;
        if let Some((player, _)) = &self.playing {
            player.set_volume(amplitude);
        }
    }

    fn silence(&mut self) {
        if let Some((player, _)) = self.playing.take() {
            player.stop();
        }
    }

    fn hold(&mut self, held: bool) {
        if let Some((player, _)) = &self.playing {
            match held {
                true => player.pause(),
                false => player.play(),
            }
        }
    }

    fn broken(&mut self) -> Option<String> {
        self.failed.lock().ok()?.take()
    }

    fn begin_clip(&mut self) {
        self.silence_clip();
        self.clip_taken.store(0, Ordering::Relaxed);
        self.clip = Some(self.channel(self.clip_amplitude));
    }

    fn append_clip(&mut self, chunk: Chunk) {
        feed(&self.clip, chunk, &self.clip_taken);
    }

    fn clip_heard(&self) -> Duration {
        heard(&self.clip_taken)
    }

    fn set_clip_amplitude(&mut self, amplitude: f32) {
        self.clip_amplitude = amplitude;
        if let Some((player, _)) = &self.clip {
            player.set_volume(amplitude);
        }
    }

    fn silence_clip(&mut self) {
        if let Some((player, _)) = self.clip.take() {
            player.stop();
        }
    }
}

/// The node's own audio output, as one output plugin.
pub struct LocalOutput {
    runner: Box<dyn Runner>,
    host: Box<dyn HostEvents>,
    /// Whether the sound device is open, which is when the device is there.
    ready: bool,
    /// What the last failure to open the sound device was, so that it is said once.
    unready: Option<String>,
    volume: u8,
    /// Whether the player last made a request audible as playing or as paused.
    transport: Option<Transport>,
    log: Vec<String>,
}

impl LocalOutput {
    /// The output on the machine's default sound device, starting at `volume` per cent.
    pub fn new(volume: u8, host: Box<dyn HostEvents>) -> Self {
        let volume = volume.min(100);
        Self::with(Box::new(Thread::start(volume)), volume, host)
    }

    /// The output on a speaker of the caller's, turned only when it is polled: for tests.
    pub fn on(speaker: Box<dyn Speaker>, volume: u8, host: Box<dyn HostEvents>) -> Self {
        let volume = volume.min(100);
        let runner = Inline {
            player: Player::new(speaker, volume),
            ready: false,
        };
        Self::with(Box::new(runner), volume, host)
    }

    fn with(runner: Box<dyn Runner>, volume: u8, host: Box<dyn HostEvents>) -> Self {
        Self {
            runner,
            host,
            ready: false,
            unready: None,
            volume,
            transport: None,
            log: Vec::new(),
        }
    }

    /// Hands the host what played since the last call.
    pub fn poll(&mut self) {
        self.poll_at(Instant::now());
    }

    /// As [`poll`](Self::poll), at a time the caller names; it matters only for an output made with
    /// [`on`](Self::on).
    pub fn poll_at(&mut self, now: Instant) {
        for event in self.runner.take(now) {
            match event {
                Event::Ready(Ok(())) => {
                    self.ready = true;
                    self.unready = None;
                    self.host.devices_changed();
                }
                Event::Ready(Err(reason)) => {
                    // A device that was there and failed is gone until it opens again.
                    if std::mem::replace(&mut self.ready, false) {
                        self.host.devices_changed();
                    }
                    if self.unready.as_ref() != Some(&reason) {
                        self.log.push(format!(
                            "{reason}; it is tried again every {}s",
                            OPEN_AGAIN.as_secs()
                        ));
                        self.unready = Some(reason);
                    }
                }
                Event::Report(Report::Transport { play, state }) => {
                    self.transport = match state {
                        Transport::Transitioning => self.transport,
                        Transport::Stopped => None,
                        audible => Some(audible),
                    };
                    self.host.transport_changed(DEVICE.into(), play, state);
                }
                Event::Report(Report::Clip { play, state }) => {
                    self.host.transport_changed(DEVICE.into(), play, state);
                }
                Event::Report(Report::Position { play, position }) => {
                    self.host.position_changed(DEVICE.into(), play, position);
                }
                Event::Report(Report::Metadata { play, metadata }) => {
                    self.host.metadata_changed(DEVICE.into(), play, metadata);
                }
                Event::Report(Report::Volume(percent)) => {
                    self.volume = percent;
                    self.host.volume_changed(DEVICE.into(), percent);
                }
                Event::Report(Report::Log(line)) => self.log.push(line),
            }
        }
    }

    /// What happened that is worth a line in the program's log.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    fn known(&self, device: &str) -> Result<(), Error> {
        match self.ready && device == DEVICE {
            true => Ok(()),
            false => Err(Error::DeviceGone),
        }
    }
}

impl Output for LocalOutput {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        let device = Device {
            id: DEVICE.into(),
            name: DEVICE_NAME.into(),
            accepts: accepted(),
            volume: true,
            announce: AnnounceStrategies {
                native_overlay: false,
                duck: true,
                pause_resume: true,
                when_silent: true,
            },
            // The node's sound card is the output's one device, so it has nothing to group with: `join` and `leave`
            // answer `not-supported`, as the contract's trait does by default (contract 0.16).
            grouping: false,
            coordinator: None,
        };
        Ok(if self.ready { vec![device] } else { vec![] })
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.known(&device)?;
        let origin = origin(request.form)?;
        self.runner.send(Command::Play {
            play: request.play,
            origin,
            start: Duration::from_millis(request.start_ms),
        });
        Ok(())
    }

    /// Plays the clip on the second channel while what plays is lowered (`duck`); the clip is reported under its own
    /// number, and a new one replaces one that sounds. A live stream is refused as a clip: it would not end, and what
    /// plays would stay lowered.
    fn announce(&mut self, device: String, clip: Clip, strategy: Overlay) -> Result<(), Error> {
        self.known(&device)?;
        let live = matches!(&clip.form, PlayableForm::HttpStream(stream) if stream.live);
        if strategy != Overlay::Duck || live {
            return Err(Error::NotSupported);
        }
        let origin = origin(clip.form)?;
        self.runner.send(Command::Announce {
            play: clip.play,
            origin,
        });
        Ok(())
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.known(&device)?;
        self.runner.send(Command::Stop);
        Ok(())
    }

    /// The player pauses a moment later and says so; it holds what it was handed, so that it goes on from there.
    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.known(&device)?;
        if self.transport != Some(Transport::Playing) {
            return Err(Error::NotPlayable("the audio output plays nothing".into()));
        }
        // Until the player says what came of it, another pause or going on would ask again.
        self.transport = None;
        self.runner.send(Command::Pause);
        Ok(())
    }

    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.known(&device)?;
        if self.transport != Some(Transport::Paused) {
            return Err(Error::NotPlayable(
                "the audio output has nothing paused".into(),
            ));
        }
        self.transport = None;
        self.runner.send(Command::Resume);
        Ok(())
    }

    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.known(&device)?;
        Ok(self.volume)
    }

    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.known(&device)?;
        // The player always takes it; it is told at once, so that a question right after has the answer.
        self.volume = percent.min(100);
        self.runner.send(Command::SetVolume(self.volume));
        Ok(())
    }
}

/// Where the sound of a form comes from, for a form the output plays.
fn origin(form: PlayableForm) -> Result<Origin, Error> {
    match form {
        PlayableForm::LocalFile(file) if plays(&file.encoding) => Ok(Origin::File(file.path)),
        PlayableForm::HttpStream(stream)
            if stream.url.starts_with("http://") && plays(&stream.encoding) =>
        {
            Ok(Origin::Stream(stream.url))
        }
        _ => Err(Error::NotSupported),
    }
}

#[cfg(test)]
mod tests {
    use super::player::amplitude;

    /// The kernel lists its sound cards in `/proc/asound/cards`; a machine without one has no device, whatever ALSA's
    /// virtual `default` says.
    #[test]
    fn a_machine_whose_kernel_lists_no_card_has_no_device() {
        assert_eq!(super::first_card("--- no soundcards ---\n"), None);
        assert_eq!(super::first_card(""), None);
        let cards = " 0 [Headphones     ]: bcm2835_headpho - bcm2835 Headphones\n\
                     \x20                     bcm2835 Headphones\n\
                     \x201 [Device         ]: USB-Audio - Made-up USB DAC\n\
                     \x20                     Made-up Maker Made-up USB DAC at usb-0000:01:00.0-1.2, full speed\n";
        assert_eq!(
            super::first_card(cards),
            Some("bcm2835 Headphones".to_owned())
        );
        assert_eq!(
            super::first_card(" 0 [Card           ]: driver\n"),
            Some("Card".to_owned()),
            "a card without a name is named by its identifier"
        );
    }

    #[test]
    fn the_volume_follows_hearing_rather_than_the_amplitude() {
        assert_eq!(amplitude(0), 0.0);
        assert_eq!(amplitude(100), 1.0);
        assert_eq!(amplitude(50), 0.25);
        assert_eq!(amplitude(200), 1.0);
    }
}
