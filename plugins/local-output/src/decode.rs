//! Decoding a file or a stream into chunks of samples, on a thread of its own, so that waiting for the network never
//! holds the sound that is already decoded.

use crate::http;
use rodio::{ChannelCount, Decoder, Sample, SampleRate, Source};
use std::fs::File;
use std::io::{Read, Seek};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};
use std::time::Duration;

/// How many samples a chunk holds at most: about 50 ms of stereo sound at 44.1 kHz.
const CHUNK: usize = 4096;

/// How many chunks wait for the player before the decoder waits for it.
const WAITING: usize = 8;

/// Samples of one shape, as the decoder made them.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub channels: ChannelCount,
    pub rate: SampleRate,
    pub samples: Vec<Sample>,
}

impl Chunk {
    /// How long the chunk sounds.
    pub fn duration(&self) -> Duration {
        let frames = self.samples.len() as f64 / f64::from(self.channels.get());
        Duration::from_secs_f64(frames / f64::from(self.rate.get()))
    }
}

/// What the decoder hands the player.
#[derive(Debug, Clone, PartialEq)]
pub enum Decoded {
    Chunk(Chunk),
    /// The item came to its end.
    Done,
    /// The item could not be opened or decoded any further, and why.
    Failed(String),
}

/// Where the sound comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    File(String),
    Stream(String),
}

/// A decoder at work. It ends when it has decoded everything, when it fails, or when it is dropped.
pub struct Decoding {
    pub chunks: Receiver<Decoded>,
    /// The titles a radio station names in its stream.
    pub titles: Receiver<String>,
    stop: Arc<AtomicBool>,
}

impl Drop for Decoding {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Starts decoding on a thread of its own.
pub fn start(origin: Origin) -> Decoding {
    let (out, chunks) = sync_channel(WAITING);
    let (titles_in, titles) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let ended = match decode(&origin, &out, titles_in, &stopped) {
            Ok(()) => Decoded::Done,
            Err(reason) => Decoded::Failed(reason),
        };
        let _ = out.send(ended);
    });
    Decoding {
        chunks,
        titles,
        stop,
    }
}

fn decode(
    origin: &Origin,
    out: &SyncSender<Decoded>,
    titles: Sender<String>,
    stop: &AtomicBool,
) -> Result<(), String> {
    match origin {
        Origin::File(path) => {
            let file = File::open(path).map_err(|error| format!("{path}: {error}"))?;
            let decoder = Decoder::try_from(file).map_err(|error| format!("{path}: {error}"))?;
            send(decoder, out, stop)
        }
        Origin::Stream(url) => {
            let stream = http::open(url, Some(titles))?;
            let mut builder = Decoder::builder().with_data(stream).with_seekable(false);
            if let Some(media_type) = media_type_of(url) {
                builder = builder.with_mime_type(media_type);
            }
            let decoder = builder.build().map_err(|error| format!("{url}: {error}"))?;
            send(decoder, out, stop)
        }
    }
}

/// A hint for the decoder from the address's extension; the decoder looks at the bytes anyway.
fn media_type_of(url: &str) -> Option<&'static str> {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let extension = path.rsplit_once('.').map(|(_, extension)| extension)?;
    Some(match extension {
        "mp3" => "audio/mpeg",
        "aac" => "audio/aac",
        "m4a" | "mp4" => "audio/mp4",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        _ => return None,
    })
}

/// Sends the decoded samples in chunks, each of one shape, until the end or until the player no longer listens.
fn send<R: Read + Seek + Send + Sync + 'static>(
    mut decoder: Decoder<R>,
    out: &SyncSender<Decoded>,
    stop: &AtomicBool,
) -> Result<(), String> {
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let channels = decoder.channels();
        let rate = decoder.sample_rate();
        // A chunk ends where the shape of the sound may change.
        let length = decoder
            .current_span_len()
            .map_or(CHUNK, |left| left.clamp(1, CHUNK));
        let samples: Vec<Sample> = decoder.by_ref().take(length).collect();
        if samples.is_empty() {
            return Ok(());
        }
        let chunk = Chunk {
            channels,
            rate,
            samples,
        };
        if out.send(Decoded::Chunk(chunk)).is_err() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_is_a_hint_of_the_type() {
        assert_eq!(
            media_type_of("http://radio.example/live.mp3?x=1"),
            Some("audio/mpeg")
        );
        assert_eq!(media_type_of("http://radio.example/live"), None);
        assert_eq!(
            media_type_of("http://radio.example/Live.AAC"),
            Some("audio/aac")
        );
    }
}
