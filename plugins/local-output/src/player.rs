//! The player: one request at a time, from its decoder to the sound device, and what the host is told of it.

use crate::decode::{self, Chunk, Decoded, Decoding, Origin};
use jukelet_plugin_api::output::{NowPlaying, Position, Transport};
use std::time::{Duration, Instant};

/// How much decoded sound the player keeps ahead of what is heard.
pub const LEAD: Duration = Duration::from_secs(3);

/// How often the position of what plays is reported.
pub const POSITION: Duration = Duration::from_secs(1);

/// Where the sound goes: the machine's audio device, or in tests a device of the test's.
pub trait Speaker {
    /// Begins a new item: what was queued before is dropped.
    fn begin(&mut self);
    fn append(&mut self, chunk: Chunk);
    /// How much of what was appended since the item began has been heard.
    fn heard(&self) -> Duration;
    /// The amplitude of the sound, from 0 to 1.
    fn set_amplitude(&mut self, amplitude: f32);
    /// Silence: what was queued is dropped.
    fn silence(&mut self);
}

/// What the player is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Play { play: u64, origin: Origin },
    Stop,
    SetVolume(u8),
}

/// What the player tells the host.
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    Transport { play: u64, state: Transport },
    Position { play: u64, position: Position },
    Metadata { play: u64, metadata: NowPlaying },
    Volume(u8),
    Log(String),
}

/// The request that plays.
struct Current {
    play: u64,
    decoding: Decoding,
    /// How much sound was handed to the speaker.
    appended: Duration,
    /// Whether the decoder has handed over everything.
    decoded: bool,
    /// Whether any sound was handed over, which is when the request plays.
    playing: bool,
    /// When the position was last reported.
    reported: Option<Instant>,
    /// How long the item is, if it has an end the player can know; a stream has none.
    live: bool,
}

pub struct Player {
    speaker: Box<dyn Speaker>,
    volume: u8,
    current: Option<Current>,
    reports: Vec<Report>,
}

/// The amplitude of a volume in per cent. Hearing is closer to the square of the amplitude than to the amplitude, so
/// that 50 per cent sounds about half as loud as 100.
pub fn amplitude(volume: u8) -> f32 {
    let share = f32::from(volume.min(100)) / 100.0;
    share * share
}

impl Player {
    pub fn new(mut speaker: Box<dyn Speaker>, volume: u8) -> Self {
        speaker.set_amplitude(amplitude(volume));
        Self {
            speaker,
            volume: volume.min(100),
            current: None,
            reports: Vec::new(),
        }
    }

    pub fn volume(&self) -> u8 {
        self.volume
    }

    pub fn handle(&mut self, command: Command) {
        match command {
            Command::Play { play, origin } => {
                self.end(Transport::Stopped);
                let live = matches!(origin, Origin::Stream(_));
                self.speaker.begin();
                self.current = Some(Current {
                    play,
                    decoding: decode::start(origin),
                    appended: Duration::ZERO,
                    decoded: false,
                    playing: false,
                    reported: None,
                    live,
                });
                self.reports.push(Report::Transport {
                    play,
                    state: Transport::Transitioning,
                });
            }
            Command::Stop => self.end(Transport::Stopped),
            Command::SetVolume(percent) => {
                self.volume = percent.min(100);
                self.speaker.set_amplitude(amplitude(self.volume));
                self.reports.push(Report::Volume(self.volume));
            }
        }
    }

    /// Hands the speaker what the decoder made, keeping [`LEAD`] ahead of what is heard, and tells the host how the
    /// request plays.
    pub fn turn(&mut self, now: Instant) {
        let Some(current) = self.current.as_mut() else {
            return;
        };
        let play = current.play;
        while !current.decoded && current.appended.saturating_sub(self.speaker.heard()) < LEAD {
            match current.decoding.chunks.try_recv() {
                Ok(Decoded::Chunk(chunk)) => {
                    current.appended += chunk.duration();
                    self.speaker.append(chunk);
                    if !current.playing {
                        current.playing = true;
                        current.reported = Some(now);
                        self.reports.push(Report::Transport {
                            play,
                            state: Transport::Playing,
                        });
                        self.reports.push(Report::Position {
                            play,
                            position: Position {
                                elapsed_ms: 0,
                                duration_ms: None,
                            },
                        });
                    }
                }
                Ok(Decoded::Done) => current.decoded = true,
                Ok(Decoded::Failed(reason)) => {
                    current.decoded = true;
                    let what = match current.playing {
                        true => "stopped",
                        false => "could not start",
                    };
                    self.reports
                        .push(Report::Log(format!("the audio output {what}: {reason}")));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => current.decoded = true,
            }
        }
        while let Ok(title) = current.decoding.titles.try_recv() {
            let metadata = match title.split_once(" - ") {
                Some((artist, title)) => NowPlaying {
                    title: Some(title.trim().to_owned()),
                    artist: Some(artist.trim().to_owned()),
                    album: None,
                },
                None => NowPlaying {
                    title: Some(title),
                    artist: None,
                    album: None,
                },
            };
            self.reports.push(Report::Metadata { play, metadata });
        }
        let heard = self.speaker.heard();
        if current.decoded && heard >= current.appended {
            return self.end(Transport::Stopped);
        }
        if current.playing
            && current
                .reported
                .is_none_or(|reported| now.duration_since(reported) >= POSITION)
        {
            current.reported = Some(now);
            let elapsed_ms = heard.min(current.appended).as_millis() as u64;
            let duration_ms =
                (current.decoded && !current.live).then_some(current.appended.as_millis() as u64);
            self.reports.push(Report::Position {
                play,
                position: Position {
                    elapsed_ms,
                    duration_ms,
                },
            });
        }
    }

    /// Whether a request plays, so that the player must turn often.
    pub fn busy(&self) -> bool {
        self.current.is_some()
    }

    pub fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }

    fn end(&mut self, state: Transport) {
        if let Some(current) = self.current.take() {
            self.speaker.silence();
            self.reports.push(Report::Transport {
                play: current.play,
                state,
            });
        }
    }
}
