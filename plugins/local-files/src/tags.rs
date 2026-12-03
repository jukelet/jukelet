//! What an audio file says of itself: its title and artist, its length, and whether it carries a picture, read with
//! Symphonia's format readers (ID3, Vorbis comments, MP4 and RIFF metadata) without decoding the sound.

use jukelet_plugin_api::types::ItemNumber;
use std::fs::File;
use std::path::Path;
use std::time::Duration;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;

/// The tags of a file, as far as it has them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration: Option<Duration>,
    /// Whether the file carries a picture in a type the contract hands over: PNG or JPEG.
    pub picture: bool,
    /// The track and the disc, each from the first revision of the metadata that gives it.
    pub track: Option<u32>,
    pub disc: Option<u32>,
}

impl Tags {
    /// Where the file stands in its album, if its tags give a track.
    pub fn number(&self) -> Option<ItemNumber> {
        let track = self.track?;
        Some(ItemNumber {
            disc: self.disc,
            track,
        })
    }
}

/// A picture a file carries, with the media type its bytes are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

/// The media type of a picture by its first bytes, whatever its tag says: PNG or JPEG, or nothing.
pub fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else {
        None
    }
}

/// The largest picture handed over, as a picture file may be at most (D11 of `plan-0.1.md`).
pub const LARGEST_PICTURE: usize = 8 * 1024 * 1024;

/// Reads the tags of the file at `path`; nothing if it cannot be read as audio. A file that makes the reader panic,
/// as a broken one might, has no tags: it must not take the node down.
pub fn read(path: &Path) -> Option<Tags> {
    std::panic::catch_unwind(|| {
        let mut tags = Tags::default();
        let mut duration = None;
        each_revision(path, |revision| take(&mut tags, revision), &mut duration)?;
        tags.duration = duration;
        Some(tags)
    })
    .ok()
    .flatten()
}

/// The first picture the file carries in PNG or JPEG.
pub fn picture(path: &Path) -> Option<Picture> {
    std::panic::catch_unwind(|| found_picture(path))
        .ok()
        .flatten()
}

fn found_picture(path: &Path) -> Option<Picture> {
    let mut found = None;
    each_revision(
        path,
        |revision| {
            for visual in revision.visuals() {
                if found.is_none()
                    && visual.data.len() <= LARGEST_PICTURE
                    && let Some(media_type) = picture_type(&visual.data)
                {
                    found = Some(Picture {
                        media_type,
                        bytes: visual.data.to_vec(),
                    });
                }
            }
        },
        &mut None,
    )?;
    found
}

/// Calls `each` with every revision of metadata the file has: before its container (ID3v2 in front of MP3) and in it
/// (Vorbis comments, MP4 atoms, RIFF info), and gives the length of its default track.
fn each_revision(
    path: &Path,
    mut each: impl FnMut(&MetadataRevision),
    duration: &mut Option<Duration>,
) -> Option<()> {
    let file = File::open(path).ok()?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(extension);
    }
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .ok()?;
    if let Some(mut before) = probed.metadata.get() {
        while let Some(revision) = before.current() {
            each(revision);
            if before.is_latest() {
                break;
            }
            before.pop();
        }
    }
    let within = probed.format.metadata();
    if let Some(revision) = within.current() {
        each(revision);
    }
    *duration = probed.format.default_track().and_then(|track| {
        let parameters = &track.codec_params;
        let frames = parameters.n_frames?;
        // The track's own time base where it has one: MP4 counts its length in the units of its header, which need
        // not be the sample rate.
        match parameters.time_base {
            Some(base) if base.numer > 0 && base.denom > 0 => {
                let time = base.calc_time(frames);
                let fraction = Duration::try_from_secs_f64(time.frac).ok()?;
                Duration::from_secs(time.seconds).checked_add(fraction)
            }
            _ => {
                let rate = parameters.sample_rate.filter(|rate| *rate > 0)?;
                Duration::try_from_secs_f64(frames as f64 / f64::from(rate)).ok()
            }
        }
    });
    Some(())
}

fn take(tags: &mut Tags, revision: &MetadataRevision) {
    for tag in revision.tags() {
        let value = tag.value.to_string().trim().to_owned();
        if value.is_empty() {
            continue;
        }
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) if tags.title.is_none() => tags.title = Some(value),
            Some(StandardTagKey::Artist) if tags.artist.is_none() => tags.artist = Some(value),
            Some(StandardTagKey::TrackNumber) if tags.track.is_none() => {
                tags.track = leading_number(&value)
            }
            Some(StandardTagKey::DiscNumber) if tags.disc.is_none() => {
                tags.disc = leading_number(&value)
            }
            _ => {}
        }
    }
    // Only a picture that `picture` hands over counts, so that an item never says it has one it cannot give.
    if revision
        .visuals()
        .iter()
        .any(|visual| visual.data.len() <= LARGEST_PICTURE && picture_type(&visual.data).is_some())
    {
        tags.picture = true;
    }
}

/// The number a track or disc tag starts with: ID3 writes "3/12" for the third of twelve, others "3" or "03". Taggers
/// write 0 for a number they do not know, so 0 is none.
fn leading_number(value: &str) -> Option<u32> {
    let digits = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    value[..digits].parse().ok().filter(|number| *number > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_read_as_tags_write_it() {
        assert_eq!(leading_number("3"), Some(3));
        assert_eq!(leading_number("03"), Some(3));
        assert_eq!(leading_number("3/12"), Some(3));
        assert_eq!(leading_number("12 of 70"), Some(12));
        assert_eq!(leading_number("A1"), None);
        assert_eq!(leading_number(""), None);
        assert_eq!(leading_number("0"), None, "unknown");
        assert_eq!(leading_number("0/12"), None, "unknown");
        assert_eq!(
            leading_number("99999999999"),
            None,
            "more than a number of tracks"
        );
    }
}
