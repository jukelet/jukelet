//! Decoding a file or a stream into chunks of samples, on a thread of its own, so that waiting for the network never
//! holds the sound that is already decoded.

use crate::http;
use rodio::{ChannelCount, Decoder, Sample, SampleRate, Source};
use std::fs::File;
use std::io::{Read, Seek};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    /// How long the item is, as its container says, when the decoder has opened it; none for a stream.
    Length(Option<Duration>),
    Chunk(Chunk),
    /// What a radio station names in its stream, said where it comes in the sound.
    Title(String),
    /// Where in the item the sound begins, when it was asked to start later on: where the decoder moved to, or the
    /// beginning, with why, for one it could not move.
    Began(Duration, Option<String>),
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
    stop: Arc<AtomicBool>,
}

impl Drop for Decoding {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Starts decoding on a thread of its own, from `from` in the item where the item can be moved there: a file can; a
/// stream is read from its beginning, and says so.
pub fn start(origin: Origin, from: Duration) -> Decoding {
    let (out, chunks) = sync_channel(WAITING);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let ended = match decode(&origin, from, &out, &stopped) {
            Ok(()) => Decoded::Done,
            Err(reason) => Decoded::Failed(reason),
        };
        let _ = out.send(ended);
    });
    Decoding { chunks, stop }
}

fn decode(
    origin: &Origin,
    from: Duration,
    out: &SyncSender<Decoded>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let failure = Arc::new(Mutex::new(None));
    let (titles_in, titles) = std::sync::mpsc::channel();
    match origin {
        Origin::File(path) => {
            let file = File::open(path).map_err(|error| format!("{path}: {error}"))?;
            // The length of the bytes lets the decoder know the length of formats that do not say it, as MP3.
            let bytes = file.metadata().map(|metadata| metadata.len()).ok();
            let file = Watched::new(file, failure.clone());
            let mut builder = Decoder::builder().with_data(file).with_seekable(true);
            if let Some(bytes) = bytes {
                builder = builder.with_byte_len(bytes);
            }
            let mut decoder = builder
                .build()
                .map_err(|error| format!("{path}: {error}"))?;
            if !from.is_zero() {
                let began = match decoder.try_seek(from) {
                    Ok(()) => Decoded::Began(from, None),
                    Err(error) => Decoded::Began(Duration::ZERO, Some(format!("{path}: {error}"))),
                };
                if out.send(began).is_err() {
                    return Ok(());
                }
            }
            send(decoder, out, stop, &failure, &titles, path, true).map(drop)
        }
        Origin::Stream(url) => {
            if !from.is_zero() {
                let unmoved = format!("{url}: a stream is read from its beginning");
                if out
                    .send(Decoded::Began(Duration::ZERO, Some(unmoved)))
                    .is_err()
                {
                    return Ok(());
                }
            }
            // A station's stream has no end: one that ends cleanly, as a chained Ogg stream does at a new track or a
            // server that closes, is opened again, a few times a minute at most.
            let mut opened: Vec<Instant> = Vec::new();
            let mut reopened = false;
            loop {
                let now = Instant::now();
                opened.retain(|at| now.duration_since(*at) < REOPENING);
                if opened.len() >= REOPENINGS {
                    return Err(format!(
                        "{url}: the stream ended {REOPENINGS} times within a minute"
                    ));
                }
                // Only the first opening says the length, which a stream does not have.
                let first = !reopened;
                reopened = true;
                opened.push(now);
                // A station that is busy, at first or when it is opened again, is asked once more a moment later:
                // a server that counts listeners may still count the one that just left.
                let stream = match http::open(url, Some(titles_in.clone())) {
                    Ok(stream) => stream,
                    Err(http::Failure {
                        busy: Some(wait), ..
                    }) => {
                        let again = Instant::now() + wait;
                        while Instant::now() < again {
                            if stop.load(Ordering::Relaxed) {
                                return Ok(());
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        http::open(url, Some(titles_in.clone()))
                            .map_err(|again| format!("{again}, also when asked again"))?
                    }
                    Err(failure) => return Err(failure.message),
                };
                let hint = media_type_of(url).map(str::to_owned).or_else(|| {
                    let named = stream.media_type.as_deref()?;
                    Some(
                        named
                            .split(';')
                            .next()
                            .unwrap_or(named)
                            .trim()
                            .to_ascii_lowercase(),
                    )
                });
                let mut builder = Decoder::builder()
                    .with_data(Watched::new(stream, failure.clone()))
                    .with_seekable(false);
                if let Some(hint) = &hint {
                    builder = builder.with_mime_type(hint);
                }
                let decoder = builder.build().map_err(|error| format!("{url}: {error}"))?;
                if !send(decoder, out, stop, &failure, &titles, url, first)?
                    || stop.load(Ordering::Relaxed)
                {
                    return Ok(());
                }
            }
        }
    }
}

/// How often a station's stream that ends is opened again within [`REOPENING`] before it counts as failed.
const REOPENINGS: usize = 3;
const REOPENING: Duration = Duration::from_secs(60);

/// A reader that remembers the last error it met: the decoder ends a stream at any error as if it had come to its
/// end, and this tells the two apart.
struct Watched<R> {
    inner: R,
    failure: Arc<Mutex<Option<String>>>,
}

impl<R> Watched<R> {
    fn new(inner: R, failure: Arc<Mutex<Option<String>>>) -> Self {
        Self { inner, failure }
    }

    fn watch<T>(&self, result: std::io::Result<T>) -> std::io::Result<T> {
        if let Err(error) = &result
            && error.kind() != std::io::ErrorKind::Unsupported
            && let Ok(mut failure) = self.failure.lock()
        {
            *failure = Some(error.to_string());
        }
        result
    }
}

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer);
        self.watch(read)
    }
}

impl<R: Seek> Seek for Watched<R> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let sought = self.inner.seek(to);
        self.watch(sought)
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

/// Sends the item's length, if `first`, then the decoded samples in chunks of whole frames of one shape, until the end
/// or until the player no longer listens. An end that came of a failure to read is a failure. Returns whether the
/// player still listens.
fn send<R: Read + Seek + Send + Sync + 'static>(
    mut decoder: Decoder<R>,
    out: &SyncSender<Decoded>,
    stop: &AtomicBool,
    failure: &Mutex<Option<String>>,
    titles: &Receiver<String>,
    what: &str,
    first: bool,
) -> Result<bool, String> {
    if first && out.send(Decoded::Length(decoder.total_duration())).is_err() {
        return Ok(false);
    }
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let channels = decoder.channels();
        let rate = decoder.sample_rate();
        // Whole frames, and of one shape: a chunk ends where the decoder's sound changes its channels or its rate.
        let width = usize::from(channels.get());
        let mut samples: Vec<Sample> = Vec::with_capacity(CHUNK);
        while samples.len() < CHUNK - CHUNK % width {
            if samples.len().is_multiple_of(width)
                && !samples.is_empty()
                && (decoder.channels() != channels || decoder.sample_rate() != rate)
            {
                break;
            }
            match decoder.next() {
                Some(sample) => samples.push(sample),
                None => break,
            }
        }
        if samples.is_empty() {
            return match failure.lock().ok().and_then(|mut failure| failure.take()) {
                Some(reason) => Err(format!("{what}: {reason}")),
                None => Ok(true),
            };
        }
        let chunk = Chunk {
            channels,
            rate,
            samples,
        };
        if out.send(Decoded::Chunk(chunk)).is_err() {
            return Ok(false);
        }
        // A title read with these samples is said after them, where it comes in the sound.
        for title in titles.try_iter() {
            if out.send(Decoded::Title(title)).is_err() {
                return Ok(false);
            }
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

#[cfg(test)]
mod watched {
    use super::*;
    use std::io::{Cursor, ErrorKind};

    /// A reader that fails after its first bytes, as a connection that breaks does.
    struct Breaks(Cursor<Vec<u8>>);

    impl Read for Breaks {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buffer)? {
                0 => Err(std::io::Error::new(
                    ErrorKind::ConnectionReset,
                    "the connection broke",
                )),
                read => Ok(read),
            }
        }
    }

    #[test]
    fn a_reader_that_breaks_is_remembered() {
        let failure = Arc::new(Mutex::new(None));
        let mut watched = Watched::new(Breaks(Cursor::new(vec![1, 2, 3])), failure.clone());
        let mut all = Vec::new();
        assert!(watched.read_to_end(&mut all).is_err());
        assert_eq!(all, [1, 2, 3]);
        assert_eq!(
            failure.lock().unwrap().as_deref(),
            Some("the connection broke")
        );
    }
}
