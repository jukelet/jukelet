//! The image service of a node (ADR 0022): the pictures that tiles show as icons, read and decoded off the node's
//! thread.
//!
//! The node asks for a picture when it draws a tile that shows one, and when a configuration names it. A thread
//! of the service reads the file and decodes it; until it has, and for good when it cannot, the tile is drawn with
//! what stands in for the picture, and the node draws it again when the picture comes. The node's thread reads no
//! file and decodes nothing, so a large, broken or slow picture cannot hold up a press.
//!
//! A picture is a file below the folder of the configuration, which the path names relative to it; a path that
//! leads out of the folder, also through a link, is refused. A file is read whole, up to [`MOST_BYTES`]; it must
//! be PNG or JPEG of at most [`LONGEST_SIDE`] pixels a side and [`MOST_PIXELS`] in all, and is kept scaled down to
//! [`KEPT_SIDE`]. The pictures in use are read again every [`LOOK`], so that a file replaced on disk under the
//! same name is shown, and one that could not be read is tried again.

use jukelet_core::config::Config;
use jukelet_domain::tile::{Icon, ImageRef};
use jukelet_render::Picture;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The largest file that is read as a picture.
pub const MOST_BYTES: u64 = 8 * 1024 * 1024;
/// The longest side of a picture that is decoded, in pixels.
pub const LONGEST_SIDE: u32 = 4096;
/// The most pixels of a picture that is decoded: 16 megapixels, more than a phone's camera takes today.
pub const MOST_PIXELS: u64 = 16 * 1024 * 1024;
/// The longest side of a picture as it is kept. An icon takes at most 60 % of a tile; the largest tile drawn,
/// 144 pixels in the WebUI, needs 86.
pub const KEPT_SIDE: u16 = 96;
/// How often the pictures in use are read again.
pub const LOOK: Duration = Duration::from_secs(5);

/// The pictures that the placements of a configuration show.
pub fn in_config(config: &Config) -> BTreeSet<ImageRef> {
    (config.screens.values())
        .flat_map(|screen| screen.placements())
        .filter_map(|placement| match &placement.icon {
            Some(Icon::Picture { image, .. }) => Some(image.clone()),
            _ => None,
        })
        .collect()
}

/// Reads and decodes a picture as the node does, on the thread that calls it, and keeps it at [`KEPT_SIDE`]; or
/// says why it cannot be shown. `jukelet config check` uses it to say so before a node runs.
pub fn read(folder: &Path, image: &ImageRef) -> Result<Picture, String> {
    let ImageRef::File(path) = image;
    match read_file(folder, path, None) {
        Outcome::Read { picture, .. } => Ok(picture),
        Outcome::Failed { reason, .. } => Err(reason),
        Outcome::Same => unreachable!("a picture read without a digest is never the same"),
    }
}

/// How a picture is named for a person.
pub fn name(image: &ImageRef) -> String {
    match image {
        ImageRef::File(path) => format!("the icon file '{path}'"),
    }
}

/// What the service knows of a picture.
enum Known {
    /// Asked for and not read yet.
    Reading,
    /// Read: the picture, a number that changes whenever the picture does, and a digest of the file.
    Read {
        picture: Rc<Picture>,
        number: u64,
        digest: u64,
    },
    /// It cannot be had, and why; with the digest of the file if the file could be read.
    Failed { reason: String, digest: Option<u64> },
}

/// A picture to read: where it is, and the digest of what was read last, to know whether it changed.
struct Job {
    image: ImageRef,
    folder: PathBuf,
    digest: Option<u64>,
}

/// What became of a job.
enum Outcome {
    /// The file is as it was.
    Same,
    Read {
        picture: Picture,
        digest: u64,
    },
    Failed {
        reason: String,
        digest: Option<u64>,
    },
}

/// The thread that reads pictures, and the two ends the node keeps of it.
struct Worker {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<(ImageRef, Outcome)>,
}

/// A change in what a picture looks like on its tiles.
pub(crate) struct Changed {
    pub(crate) image: ImageRef,
    /// The number of the picture it had before, whose drawn tiles are no longer of use.
    pub(crate) before: Option<u64>,
}

/// The pictures of a node.
pub(crate) struct Pictures {
    /// The folder that paths are relative to; without one no picture file is read.
    folder: Option<PathBuf>,
    known: BTreeMap<ImageRef, Known>,
    /// The pictures the configuration names, which are kept and read again; others are forgotten.
    in_use: BTreeSet<ImageRef>,
    worker: Option<Worker>,
    /// Jobs handed to the worker and not answered yet.
    pending: usize,
    /// Answers taken from the worker while waiting, and not handed on yet.
    answered: Vec<(ImageRef, Outcome)>,
    /// Time since the pictures were last read again.
    since_look: Duration,
    next_number: u64,
}

impl Pictures {
    pub(crate) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            known: BTreeMap::new(),
            in_use: BTreeSet::new(),
            worker: None,
            pending: 0,
            answered: Vec::new(),
            since_look: Duration::ZERO,
            next_number: 0,
        }
    }

    /// The picture, with its number, if it has been read. A picture the service does not know yet is asked for.
    pub(crate) fn get(&mut self, image: &ImageRef) -> Option<(Rc<Picture>, u64)> {
        match self.known.get(image) {
            Some(Known::Read {
                picture, number, ..
            }) => Some((picture.clone(), *number)),
            Some(_) => None,
            None => {
                self.ask(image, None);
                None
            }
        }
    }

    /// Says which pictures the configuration names: those not read yet are asked for, so that a screen opened
    /// later finds them read, and those it no longer names are forgotten.
    pub(crate) fn use_only(&mut self, images: BTreeSet<ImageRef>) {
        self.known.retain(|image, _| images.contains(image));
        for image in &images {
            if !self.known.contains_key(image) {
                self.ask(image, None);
            }
        }
        self.in_use = images;
    }

    /// Lets time pass; every [`LOOK`] the pictures in use are read again.
    pub(crate) fn advance(&mut self, elapsed: Duration) {
        self.since_look += elapsed;
        if self.since_look < LOOK {
            return;
        }
        self.since_look = Duration::ZERO;
        let again: Vec<(ImageRef, Option<u64>)> = (self.in_use.iter())
            .filter_map(|image| match self.known.get(image) {
                Some(Known::Read { digest, .. }) => Some((image.clone(), Some(*digest))),
                Some(Known::Failed { digest, .. }) => Some((image.clone(), *digest)),
                Some(Known::Reading) | None => None,
            })
            .collect();
        for (image, digest) in again {
            self.ask(&image, digest);
        }
    }

    /// Waits until every picture asked for has been answered, or until `timeout` has passed; says whether all
    /// were. The answers are kept for [`Pictures::take`].
    pub(crate) fn wait(&mut self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        while self.pending > 0 {
            let Some(worker) = &self.worker else { break };
            let left = until.saturating_duration_since(Instant::now());
            match worker.done.recv_timeout(left) {
                Ok(answer) => {
                    self.pending -= 1;
                    self.answered.push(answer);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        true
    }

    /// Takes what the worker has answered, without waiting, and returns the pictures whose look changed, with
    /// lines for the log: a picture that cannot be shown, and one that can again.
    pub(crate) fn take(&mut self) -> (Vec<Changed>, Vec<String>) {
        let mut answers = std::mem::take(&mut self.answered);
        if let Some(worker) = &self.worker {
            loop {
                match worker.done.try_recv() {
                    Ok(answer) => {
                        self.pending -= 1;
                        answers.push(answer);
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        // The thread is gone, which only a fault outside the decoders can cause: what it had
                        // not answered is answered here, and the next job starts a new thread.
                        self.worker = None;
                        let reason = "the thread that reads pictures stopped".to_owned();
                        let lost = (self.known.iter())
                            .filter(|(_, known)| matches!(known, Known::Reading))
                            .map(|(image, _)| {
                                (
                                    image.clone(),
                                    Outcome::Failed {
                                        reason: reason.clone(),
                                        digest: None,
                                    },
                                )
                            });
                        answers.extend(lost.collect::<Vec<_>>());
                        self.pending = 0;
                        break;
                    }
                }
            }
        }
        let mut changed = Vec::new();
        let mut log = Vec::new();
        for (image, outcome) in answers {
            // A picture the configuration no longer names is not kept.
            let Some(known) = self.known.get_mut(&image) else {
                continue;
            };
            let before = match known {
                Known::Read { number, .. } => Some(*number),
                _ => None,
            };
            let failed_before = match known {
                Known::Failed { reason, .. } => Some(reason.clone()),
                _ => None,
            };
            match outcome {
                // Read again and found as it was.
                Outcome::Same => {}
                Outcome::Read { picture, digest } => {
                    self.next_number += 1;
                    *known = Known::Read {
                        picture: Rc::new(picture),
                        number: self.next_number,
                        digest,
                    };
                    if failed_before.is_some() {
                        log.push(format!("{}: the picture can be shown now", name(&image)));
                    }
                    changed.push(Changed { image, before });
                }
                Outcome::Failed { reason, digest } => {
                    if failed_before.as_ref() != Some(&reason) {
                        log.push(format!(
                            "{}: the picture cannot be shown, and its tiles show what stands in for it: {reason}",
                            name(&image)
                        ));
                    }
                    *known = Known::Failed { reason, digest };
                    if before.is_some() {
                        changed.push(Changed { image, before });
                    }
                }
            }
        }
        (changed, log)
    }

    /// Hands a job to the worker, which is started when the first job comes.
    fn ask(&mut self, image: &ImageRef, digest: Option<u64>) {
        let Some(folder) = self.folder.clone() else {
            let reason =
                "this node reads no picture files: it was started without the folder of its \
                          configuration"
                    .to_owned();
            self.known.entry(image.clone()).or_insert(Known::Reading);
            self.answered.push((
                image.clone(),
                Outcome::Failed {
                    reason,
                    digest: None,
                },
            ));
            return;
        };
        if self.worker.is_none() {
            match start() {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => {
                    let reason = format!("no thread to read pictures could be started: {error}");
                    self.answered.push((
                        image.clone(),
                        Outcome::Failed {
                            reason,
                            digest: None,
                        },
                    ));
                    self.known.entry(image.clone()).or_insert(Known::Reading);
                    return;
                }
            }
        }
        let Some(worker) = &self.worker else { return };
        let job = Job {
            image: image.clone(),
            folder,
            digest,
        };
        if worker.jobs.send(job).is_ok() {
            self.pending += 1;
        }
        self.known.entry(image.clone()).or_insert(Known::Reading);
    }
}

/// Starts the thread that reads pictures. It ends when the node drops its end of the jobs; nobody waits for it,
/// so that a file system that stopped answering cannot hold the program when it ends.
fn start() -> std::io::Result<Worker> {
    let (jobs, inbox) = mpsc::channel::<Job>();
    let (outbox, done) = mpsc::channel();
    std::thread::Builder::new()
        .name("jukelet-pictures".into())
        .spawn(move || {
            while let Ok(job) = inbox.recv() {
                let outcome = match &job.image {
                    ImageRef::File(path) => read_file(&job.folder, path, job.digest),
                };
                if outbox.send((job.image, outcome)).is_err() {
                    return;
                }
            }
        })?;
    Ok(Worker { jobs, done })
}

/// Reads and decodes the picture file at `path` below `folder`, unless its bytes have the digest `known`.
fn read_file(folder: &Path, path: &str, known: Option<u64>) -> Outcome {
    let failed = |reason: String, digest| Outcome::Failed { reason, digest };
    let bytes = match contents(folder, path) {
        Ok(bytes) => bytes,
        Err(reason) => return failed(reason, None),
    };
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let digest = hasher.finish();
    if known == Some(digest) {
        return Outcome::Same;
    }
    // A decoder that panics on a broken file must not take the thread, and with it every picture, along.
    match catch_unwind(AssertUnwindSafe(|| decode(&bytes))) {
        Ok(Ok(picture)) => Outcome::Read {
            picture: picture.fit_within(KEPT_SIDE),
            digest,
        },
        Ok(Err(reason)) => failed(reason, Some(digest)),
        Err(_) => failed("the decoder failed on this file".into(), Some(digest)),
    }
}

/// The bytes of the file at `path` below `folder`, if it is a file there and not too large.
fn contents(folder: &Path, path: &str) -> Result<Vec<u8>, String> {
    let folder = folder
        .canonicalize()
        .map_err(|error| format!("the folder of the configuration cannot be read: {error}"))?;
    let file = match folder.join(path).canonicalize() {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("there is no such file".into());
        }
        Err(error) => return Err(format!("the file cannot be read: {error}")),
    };
    // The path itself cannot leave the folder (validation refuses `..`); a link can.
    if !file.starts_with(&folder) {
        return Err(format!(
            "the file is outside the folder of the configuration ({}), through a link",
            folder.display()
        ));
    }
    // Only a plain file is opened: opening a named pipe would wait for a writer, and the thread with it.
    let plain = std::fs::metadata(&file)
        .map_err(|error| format!("the file cannot be read: {error}"))?
        .is_file();
    if !plain {
        return Err("it is not a file".into());
    }
    let opened =
        std::fs::File::open(&file).map_err(|error| format!("the file cannot be read: {error}"))?;
    let metadata = opened
        .metadata()
        .map_err(|error| format!("the file cannot be read: {error}"))?;
    if !metadata.is_file() {
        return Err("it is not a file".into());
    }
    if metadata.len() > MOST_BYTES {
        return Err(too_large(metadata.len()));
    }
    // The file may grow while it is read; no more than the limit is taken.
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    opened
        .take(MOST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("the file cannot be read: {error}"))?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(too_large(bytes.len() as u64));
    }
    Ok(bytes)
}

fn too_large(bytes: u64) -> String {
    format!(
        "the file has {} KiB, and a picture file has at most {} MiB",
        bytes.div_ceil(1024),
        MOST_BYTES / 1024 / 1024
    )
}

/// Decodes PNG or JPEG, which the file's first bytes tell apart, whatever its name says.
fn decode(bytes: &[u8]) -> Result<Picture, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        jpeg(bytes)
    } else {
        Err("it is neither a PNG nor a JPEG picture".into())
    }
}

/// Checks the size of a picture before its pixels are decoded.
fn check_size(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("the picture has no pixels".into());
    }
    if width > LONGEST_SIDE
        || height > LONGEST_SIDE
        || u64::from(width) * u64::from(height) > MOST_PIXELS
    {
        return Err(format!(
            "the picture has {width} × {height} pixels, and a picture has at most {LONGEST_SIDE} a side and {} \
             megapixels",
            MOST_PIXELS / 1024 / 1024
        ));
    }
    Ok(())
}

fn png(bytes: &[u8]) -> Result<Picture, String> {
    let broken = |error: png::DecodingError| format!("the PNG picture is broken: {error}");
    let limits = png::Limits {
        // The decoded picture, eight bits a channel, and room for what the decoder keeps besides.
        bytes: (MOST_PIXELS * 4 + 1024 * 1024) as usize,
    };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let (width, height) = (reader.info().width, reader.info().height);
    check_size(width, height)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| "the PNG picture is too large to decode".to_owned())?;
    let mut buffer = vec![0; size];
    // Of an animated picture, the first frame.
    let frame = reader.next_frame(&mut buffer).map_err(broken)?;
    buffer.truncate(frame.buffer_size());
    let rgba: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => (buffer.as_chunks::<3>().0.iter())
            .flat_map(|[red, green, blue]| [*red, *green, *blue, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => (buffer.as_chunks::<2>().0.iter())
            .flat_map(|[grey, alpha]| [*grey, *grey, *grey, *alpha])
            .collect(),
        png::ColorType::Grayscale => buffer
            .iter()
            .flat_map(|grey| [*grey, *grey, *grey, 255])
            .collect(),
        png::ColorType::Indexed => {
            return Err("the PNG picture has a palette that was not expanded".into());
        }
    };
    picture(width, height, rgba)
}

fn jpeg(bytes: &[u8]) -> Result<Picture, String> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;

    // The decoder's own limit of a side is higher than [`LONGEST_SIDE`]; the size is checked below, from the header,
    // so that a picture too large for an icon is refused with the same words whatever its format.
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let broken = |error| format!("the JPEG picture is broken: {error:?}");
    decoder.decode_headers().map_err(broken)?;
    let info = decoder
        .info()
        .ok_or_else(|| "the JPEG picture has no size".to_owned())?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    check_size(width, height)?;
    let rgba = decoder.decode().map_err(broken)?;
    picture(width, height, rgba)
}

fn picture(width: u32, height: u32, rgba: Vec<u8>) -> Result<Picture, String> {
    let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err("the picture is too large".into());
    };
    Picture::new(width, height, rgba)
        .ok_or_else(|| "the decoder gave fewer pixels than the picture has".into())
}
