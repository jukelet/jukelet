//! An output: something that plays sound (`interface output`).
//!
//! A device the output does not have is answered with [`Error::DeviceGone`], a form the device does not accept
//! with [`Error::NotSupported`], and so is a volume asked of a device that has none. The output suite of
//! `jukelet-sdk` checks these rules.

use crate::types::{Error, PlayableForm};
use alloc::string::String;
use alloc::vec::Vec;

/// What the output accepts, matched against playable forms (ADR 0015).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AcceptedForms {
    /// Services whose URIs the device plays with its own client.
    pub services: Vec<String>,
    /// Schemes of HTTP streams the device fetches itself: `http`, `https`.
    pub http_schemes: Vec<String>,
    pub local_files: bool,
    /// The containers and the codecs the device plays, in the words of
    /// [`Encoding`](crate::types::Encoding). A stream or a file whose encoding names a container or a codec
    /// that is not listed is not accepted; one that does not say is accepted and may fail when it is played.
    pub containers: Vec<String>,
    pub codecs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub accepts: AcceptedForms,
    /// Whether the device's volume can be read and set.
    pub volume: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    Transitioning,
    Playing,
    Paused,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayRequest {
    /// The core's number for this request. Every report about it names the number, so that the end of an item
    /// that was replaced is not taken for the end of its replacement. A report names the number only for this
    /// request: when someone else plays on the device, the request is reported `stopped`, and nothing is
    /// reported of what the other plays.
    pub play: u64,
    /// A form the device accepts, after any transformer.
    pub form: PlayableForm,
    /// The item's title as the household knows it, for a device that shows what it plays.
    pub title: String,
    /// Where to start, in milliseconds from the start of the item: where the listener left it, or 0 (contract 0.4,
    /// D25). A device that cannot start at a position starts at the beginning and seeks there itself; its first
    /// position event for the request says where it really began. Live streams are asked from 0.
    pub start_ms: u64,
}

/// How far a request has played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// From the start of the item; for a live stream, from when the device started it.
    pub elapsed_ms: u64,
    /// How long the item is; none for a live stream and when the device does not know.
    pub duration_ms: Option<u64>,
}

/// What a device says it plays within a request, such as the song a radio station names in its stream.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NowPlaying {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

pub trait Output {
    fn devices(&mut self) -> Result<Vec<Device>, Error>;
    /// Starts the request, replacing what the device plays. Returns when the device has taken the request, not
    /// when sound comes out; progress is reported with
    /// [`transport_changed`](crate::host_events::HostEvents::transport_changed).
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error>;
    fn stop(&mut self, device: String) -> Result<(), Error>;
    /// Pauses what the device plays, so that [`resume`](Self::resume) goes on from where it was. The device reports
    /// `paused` for the request with
    /// [`transport_changed`](crate::host_events::HostEvents::transport_changed); a device that plays nothing
    /// answers `not-playable`.
    fn pause(&mut self, device: String) -> Result<(), Error>;
    /// Goes on playing what the device paused, and reports `playing` for the request; a device that has nothing
    /// paused answers `not-playable`.
    fn resume(&mut self, device: String) -> Result<(), Error>;
    /// The device's volume, in per cent of its loudest.
    fn volume(&mut self, device: String) -> Result<u8, Error>;
    /// Sets the device's volume, in per cent of its loudest; the host sends no more than 100. The device reports
    /// the volume it took with [`volume_changed`](crate::host_events::HostEvents::volume_changed), also when that
    /// is the volume it had.
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error>;
}
