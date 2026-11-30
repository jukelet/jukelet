//! Decoding of picture files (ADR 0022, pipeline point 2: the renderer decodes images). A pure function from the
//! bytes of a file to a [`Picture`], with the limits as arguments; it reads no file and keeps nothing. The host's
//! image service reads the files, on a thread of its own, and calls it.
//!
//! Only with the feature `decode`, which the hosts of the Full and Lite variants enable: the decoders need the
//! standard library, and the Embedded variant prepares its pictures before they reach the device (ADR 0022).

use crate::picture::Picture;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

/// How large a picture may be. A picture is checked against them from its header, before its pixels are decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The longest side, in pixels.
    pub longest_side: u32,
    /// The most pixels in all.
    pub most_pixels: u64,
}

/// Why a picture file cannot be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// The file is neither PNG nor JPEG, by its first bytes.
    UnknownFormat,
    /// The header says the picture has no pixels.
    NoPixels,
    /// The header says the picture is larger than the limits.
    TooLarge {
        width: u32,
        height: u32,
        limits: Limits,
    },
    /// The file is of a known format and cannot be decoded; the format and the decoder's reason.
    Broken {
        format: &'static str,
        reason: String,
    },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat => f.write_str("it is neither a PNG nor a JPEG picture"),
            Self::NoPixels => f.write_str("the picture has no pixels"),
            Self::TooLarge {
                width,
                height,
                limits,
            } => write!(
                f,
                "the picture has {width} × {height} pixels, and a picture has at most {} a side and {} megapixels",
                limits.longest_side,
                limits.most_pixels / 1024 / 1024
            ),
            Self::Broken { format, reason } => {
                write!(f, "the {format} picture is broken: {reason}")
            }
        }
    }
}

impl core::error::Error for DecodeError {}

/// Decodes a PNG or JPEG picture, which the file's first bytes tell apart, whatever its name says. Of an animated
/// PNG, the first frame.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Picture, DecodeError> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes, limits)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        jpeg(bytes, limits)
    } else {
        Err(DecodeError::UnknownFormat)
    }
}

fn check_size(width: u32, height: u32, limits: &Limits) -> Result<(), DecodeError> {
    if width == 0 || height == 0 {
        return Err(DecodeError::NoPixels);
    }
    if width > limits.longest_side
        || height > limits.longest_side
        || u64::from(width) * u64::from(height) > limits.most_pixels
    {
        return Err(DecodeError::TooLarge {
            width,
            height,
            limits: *limits,
        });
    }
    Ok(())
}

fn png(bytes: &[u8], limits: &Limits) -> Result<Picture, DecodeError> {
    let broken = |reason: String| DecodeError::Broken {
        format: "PNG",
        reason,
    };
    let memory = png::Limits {
        // The decoded picture, eight bits a channel, and room for what the decoder keeps besides.
        bytes: usize::try_from(limits.most_pixels * 4 + 1024 * 1024).unwrap_or(usize::MAX),
    };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), memory);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|error| broken(format!("{error}")))?;
    let (width, height) = (reader.info().width, reader.info().height);
    check_size(width, height, limits)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| broken("it is too large to decode".into()))?;
    let mut buffer = vec![0; size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|error| broken(format!("{error}")))?;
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
        png::ColorType::Indexed => return Err(broken("its palette was not expanded".into())),
    };
    picture(width, height, rgba, "PNG")
}

fn jpeg(bytes: &[u8], limits: &Limits) -> Result<Picture, DecodeError> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;

    let broken = |reason: String| DecodeError::Broken {
        format: "JPEG",
        reason,
    };
    // The decoder's own limit of a side is higher than the limits here; the size is checked below, from the
    // header, so that a picture too large for an icon is refused with the same words whatever its format.
    // Strict: a picture whose body ends early is refused rather than filled in (found by the review of B4). A
    // complete body under a header that claims a larger picture is still accepted, and the rest filled in; the
    // limits bound what that costs.
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_strict_mode(true);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|error| broken(reason_of(&error)))?;
    let info = decoder
        .info()
        .ok_or_else(|| broken("it has no size".into()))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    check_size(width, height, limits)?;
    let rgba = decoder
        .decode()
        .map_err(|error| broken(reason_of(&error)))?;
    picture(width, height, rgba, "JPEG")
}

/// The decoder's reason in plain words: it says its reasons with the quotes and escapes of Rust's debugging form,
/// some with a line break at the end, which would split and quote a line of the log.
fn reason_of(error: &impl fmt::Display) -> String {
    let said = format!("{error}");
    let said = said.trim().trim_matches('"').replace("\\n", " ");
    String::from(said.trim())
}

fn picture(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    format: &'static str,
) -> Result<Picture, DecodeError> {
    let broken = |reason: &str| DecodeError::Broken {
        format,
        reason: reason.into(),
    };
    let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(broken("it is too large"));
    };
    Picture::new(width, height, rgba)
        .ok_or_else(|| broken("the decoder gave fewer pixels than the picture has"))
}
