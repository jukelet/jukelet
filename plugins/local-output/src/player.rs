//! The player: one request at a time, from its decoder to the sound device, and what the host is told of it; and over
//! it, one clip of an announcement at a time on a second channel, while the request is lowered (`duck`, ADR 0021).

use crate::decode::{self, Chunk, Decoded, Decoding, Origin};
use jukelet_plugin_api::output::{NowPlaying, Position, Transport};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How much decoded sound the player keeps ahead of what is heard.
pub const LEAD: Duration = Duration::from_secs(3);

/// How often the position of what plays is reported.
pub const POSITION: Duration = Duration::from_secs(1);

/// How long the player lets the device play what it was handed last before it ends an item: the device holds some
/// sound of its own after it has taken it.
pub const TAIL: Duration = Duration::from_millis(300);

/// How much less than what was handed over may be counted as heard when everything was: what is heard is counted in
/// whole nanoseconds a sample, which comes out a little short of the length of the chunks.
pub const ROUNDING: Duration = Duration::from_millis(50);

/// How loud what plays is while a clip sounds over it, as a share of the volume: about a third, so that the clip is
/// understood and what plays is still there. The clip sounds at the volume itself, never louder than what played.
pub const DUCKED: f32 = 0.3;

/// Where the sound goes: the machine's audio device, or in tests a device of the test's.
pub trait Speaker {
    /// Begins a new item: what was queued before is dropped.
    fn begin(&mut self);
    fn append(&mut self, chunk: Chunk);
    /// How much of what was appended since the item began has been taken to be heard; silence that fills a wait for
    /// the decoder is not counted.
    fn heard(&self) -> Duration;
    /// The amplitude of the sound, from 0 to 1.
    fn set_amplitude(&mut self, amplitude: f32);
    /// Silence: what was queued is dropped.
    fn silence(&mut self);
    /// Holds what is queued, or lets it go on; nothing is dropped.
    fn hold(&mut self, held: bool);
    /// Why the device stopped working, if it did, as one that was unplugged does.
    fn broken(&mut self) -> Option<String> {
        None
    }
    /// Begins a clip on the second channel, mixed with what plays: a clip queued before is dropped.
    fn begin_clip(&mut self);
    fn append_clip(&mut self, chunk: Chunk);
    /// How much of what was appended since the clip began has been taken to be heard.
    fn clip_heard(&self) -> Duration;
    /// The amplitude of the clip, from 0 to 1.
    fn set_clip_amplitude(&mut self, amplitude: f32);
    /// Silence on the second channel: the clip queued is dropped.
    fn silence_clip(&mut self);
}

/// What the player is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Plays from `start` in the item, where it can be moved there.
    Play {
        play: u64,
        origin: Origin,
        start: Duration,
    },
    Stop,
    Pause,
    Resume,
    SetVolume(u8),
    /// Plays a clip over what plays, which is lowered while it sounds; a clip that sounded is replaced.
    Announce {
        play: u64,
        origin: Origin,
    },
}

/// What the player tells the host.
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    Transport {
        play: u64,
        state: Transport,
    },
    /// How a clip plays, under its own number: not what the request does.
    Clip {
        play: u64,
        state: Transport,
    },
    Position {
        play: u64,
        position: Position,
    },
    Metadata {
        play: u64,
        metadata: NowPlaying,
    },
    Volume(u8),
    Log(String),
}

/// The request that plays.
struct Current {
    play: u64,
    /// Where the sound comes from, for a stream that is opened again when it goes on after a pause.
    origin: Origin,
    /// The decoder at work; none while a stream is paused, so that its connection is not held open unread.
    decoding: Option<Decoding>,
    /// How much sound was handed to the speaker.
    appended: Duration,
    /// How long the item is, as its container says; none for a stream.
    length: Option<Duration>,
    /// Whether the decoder has handed over everything.
    decoded: bool,
    /// Whether any sound was handed over, which is when the request plays.
    playing: bool,
    /// When the position was last reported.
    reported: Option<Instant>,
    /// The titles a station named, each with how much sound had been handed over when it came, so that it is said
    /// when that sound is heard.
    titles: VecDeque<(Duration, String)>,
    /// When everything handed over was heard: the item ends a moment later.
    drained: Option<Instant>,
    /// Whether the request is paused: the speaker holds what it was handed, and the decoder waits for room.
    paused: bool,
    /// How much of a stream was heard before it was last opened again, so that its position goes on from there.
    before: Duration,
}

/// The clip that sounds over the request.
struct Clip {
    play: u64,
    decoding: Decoding,
    /// How much sound was handed to the second channel.
    appended: Duration,
    /// Whether the decoder has handed over everything.
    decoded: bool,
    /// Whether any sound was handed over, which is when the clip plays.
    playing: bool,
    /// When everything handed over was heard: the clip ends a moment later.
    drained: Option<Instant>,
}

pub struct Player {
    speaker: Box<dyn Speaker>,
    volume: u8,
    current: Option<Current>,
    clip: Option<Clip>,
    reports: Vec<Report>,
}

/// The amplitude of a volume in per cent. Hearing is closer to the square of the amplitude than to the amplitude, so
/// that 50 per cent sounds about half as loud as 100.
pub fn amplitude(volume: u8) -> f32 {
    let share = f32::from(volume.min(100)) / 100.0;
    share * share
}

fn what_plays(title: String) -> NowPlaying {
    match title.split_once(" - ") {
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
    }
}

impl Player {
    pub fn new(speaker: Box<dyn Speaker>, volume: u8) -> Self {
        let mut player = Self {
            speaker,
            volume: volume.min(100),
            current: None,
            clip: None,
            reports: Vec::new(),
        };
        player.level();
        player
    }

    /// Sets the amplitudes of the two channels: the clip at the volume, and what plays at the volume, or lowered to
    /// [`DUCKED`] of it while a clip sounds.
    fn level(&mut self) {
        let full = amplitude(self.volume);
        let main = match self.clip {
            Some(_) => full * DUCKED * DUCKED,
            None => full,
        };
        self.speaker.set_amplitude(main);
        self.speaker.set_clip_amplitude(full);
    }

    pub fn volume(&self) -> u8 {
        self.volume
    }

    pub fn handle(&mut self, command: Command) {
        match command {
            Command::Play {
                play,
                origin,
                start,
            } => {
                self.end(Transport::Stopped);
                self.speaker.begin();
                self.current = Some(Current {
                    play,
                    decoding: Some(decode::start(origin.clone(), start)),
                    origin,
                    appended: Duration::ZERO,
                    length: None,
                    decoded: false,
                    playing: false,
                    reported: None,
                    titles: VecDeque::new(),
                    drained: None,
                    paused: false,
                    before: Duration::ZERO,
                });
                self.reports.push(Report::Transport {
                    play,
                    state: Transport::Transitioning,
                });
            }
            // A stop ends the clip too (contract 0.7).
            Command::Stop => {
                self.end(Transport::Stopped);
                self.end_clip();
            }
            Command::Announce { play, origin } => {
                self.end_clip();
                self.speaker.begin_clip();
                self.clip = Some(Clip {
                    play,
                    decoding: decode::start(origin, Duration::ZERO),
                    appended: Duration::ZERO,
                    decoded: false,
                    playing: false,
                    drained: None,
                });
                self.level();
                self.reports.push(Report::Clip {
                    play,
                    state: Transport::Transitioning,
                });
            }
            Command::Pause | Command::Resume => {
                let pause = command == Command::Pause;
                match self.current.as_mut() {
                    // Only what plays is paused, and only what is paused goes on; a request still starting has no
                    // sound to hold.
                    Some(current) if current.playing && current.paused != pause => {
                        current.paused = pause;
                        // Its position is told again from when it goes on.
                        current.reported = None;
                        if let Origin::Stream(_) = current.origin {
                            // A live stream is not held: a server drops a listener that does not read, and what
                            // was held would be old. It is closed, and opened again when it goes on.
                            match pause {
                                true => {
                                    current.before += self.speaker.heard().min(current.appended);
                                    current.decoding = None;
                                    self.speaker.silence();
                                }
                                false => {
                                    self.speaker.begin();
                                    current.decoding =
                                        Some(decode::start(current.origin.clone(), Duration::ZERO));
                                    // It is read again from its beginning, so its position is counted from there:
                                    // what was heard before the pause would be told as if it went on (found by the
                                    // review of D2).
                                    current.before = Duration::ZERO;
                                    current.appended = Duration::ZERO;
                                    current.decoded = false;
                                    current.titles.clear();
                                    current.drained = None;
                                    // It plays again once sound comes, which is said then.
                                    current.playing = false;
                                }
                            }
                        }
                        self.speaker.hold(pause);
                        self.reports.push(Report::Transport {
                            play: current.play,
                            state: match (pause, current.playing) {
                                (true, _) => Transport::Paused,
                                (false, true) => Transport::Playing,
                                (false, false) => Transport::Transitioning,
                            },
                        });
                    }
                    _ => self.reports.push(Report::Log(format!(
                        "the audio output has nothing to {}",
                        if pause { "pause" } else { "go on with" }
                    ))),
                }
            }
            Command::SetVolume(percent) => {
                self.volume = percent.min(100);
                self.level();
                self.reports.push(Report::Volume(self.volume));
            }
        }
    }

    /// Hands the speaker what the decoder made, keeping [`LEAD`] ahead of what is heard, and tells the host how the
    /// request plays. Returns why the device broke, if it did; what played on it is over.
    pub fn turn(&mut self, now: Instant) -> Option<String> {
        if let Some(reason) = self.speaker.broken() {
            if self.current.is_some() || self.clip.is_some() {
                self.reports
                    .push(Report::Log(format!("the sound device failed: {reason}")));
            }
            if let Some(current) = self.current.take() {
                self.reports.push(Report::Transport {
                    play: current.play,
                    state: Transport::Stopped,
                });
            }
            if let Some(clip) = self.clip.take() {
                self.reports.push(Report::Clip {
                    play: clip.play,
                    state: Transport::Stopped,
                });
            }
            return Some(reason);
        }
        self.turn_clip(now);
        self.turn_request(now);
        None
    }

    /// Hands the second channel what the clip's decoder made, and ends the clip once it was heard, which raises what
    /// plays again.
    fn turn_clip(&mut self, now: Instant) {
        let Some(clip) = self.clip.as_mut() else {
            return;
        };
        while !clip.decoded && clip.appended.saturating_sub(self.speaker.clip_heard()) < LEAD {
            match clip.decoding.chunks.try_recv() {
                Ok(Decoded::Chunk(chunk)) => {
                    clip.appended += chunk.duration();
                    self.speaker.append_clip(chunk);
                    if !clip.playing {
                        clip.playing = true;
                        self.reports.push(Report::Clip {
                            play: clip.play,
                            state: Transport::Playing,
                        });
                    }
                }
                Ok(Decoded::Length(_) | Decoded::Began(..) | Decoded::Title(_)) => {}
                Ok(Decoded::Done) => clip.decoded = true,
                Ok(Decoded::Failed(reason)) => {
                    clip.decoded = true;
                    self.reports.push(Report::Log(format!(
                        "the audio output could not play an announcement: {reason}"
                    )));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => clip.decoded = true,
            }
        }
        if clip.decoded && self.speaker.clip_heard() + ROUNDING >= clip.appended {
            let drained = *clip.drained.get_or_insert(now);
            if now.saturating_duration_since(drained) >= TAIL {
                self.end_clip();
            }
        }
    }

    /// The request's part of [`turn`](Self::turn).
    fn turn_request(&mut self, now: Instant) {
        let Some(current) = self.current.as_mut() else {
            return;
        };
        let play = current.play;
        while !current.decoded && current.appended.saturating_sub(self.speaker.heard()) < LEAD {
            let Some(decoding) = &current.decoding else {
                break;
            };
            match decoding.chunks.try_recv() {
                Ok(Decoded::Length(length)) => current.length = length,
                // The position counts from where the sound begins, which the first position says (D25).
                Ok(Decoded::Began(at, unmoved)) => {
                    current.before = at;
                    if let Some(reason) = unmoved {
                        self.reports.push(Report::Log(format!(
                            "the audio output plays from the beginning: {reason}"
                        )));
                    }
                }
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
                                elapsed_ms: current.before.as_millis() as u64,
                                duration_ms: current.length.map(|length| length.as_millis() as u64),
                            },
                        });
                    }
                }
                Ok(Decoded::Title(title)) => current.titles.push_back((current.appended, title)),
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
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    current.decoded = true;
                    self.reports.push(Report::Log(
                        "the audio output's decoder stopped unexpectedly".into(),
                    ));
                }
            }
        }
        let heard = self.speaker.heard();
        while let Some((at, _)) = current.titles.front()
            && *at <= heard
        {
            let (_, title) = current.titles.pop_front().expect("there is a first");
            self.reports.push(Report::Metadata {
                play,
                metadata: what_plays(title),
            });
        }
        if current.decoded && heard + ROUNDING >= current.appended {
            let drained = *current.drained.get_or_insert(now);
            if now.saturating_duration_since(drained) >= TAIL {
                self.end(Transport::Stopped);
            }
            return;
        }
        if current.playing
            && !current.paused
            && current
                .reported
                .is_none_or(|reported| now.duration_since(reported) >= POSITION)
        {
            current.reported = Some(now);
            let elapsed_ms = (current.before + heard.min(current.appended)).as_millis() as u64;
            let duration_ms = current.length.map(|length| length.as_millis() as u64);
            self.reports.push(Report::Position {
                play,
                position: Position {
                    elapsed_ms,
                    duration_ms,
                },
            });
        }
    }

    /// Whether a request or a clip plays, so that the player must turn often.
    pub fn busy(&self) -> bool {
        self.current.is_some() || self.clip.is_some()
    }

    pub fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }

    /// Ends the clip, if one sounds, and raises what plays again.
    fn end_clip(&mut self) {
        if let Some(clip) = self.clip.take() {
            self.speaker.silence_clip();
            self.level();
            self.reports.push(Report::Clip {
                play: clip.play,
                state: Transport::Stopped,
            });
        }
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
