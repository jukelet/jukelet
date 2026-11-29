//! An output: something that plays sound (`interface output`).
//!
//! A device the output does not have is answered with [`Error::DeviceGone`], and a form the device does not
//! accept with [`Error::NotSupported`]. The output suite of `jukelet-sdk` checks these rules.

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub accepts: AcceptedForms,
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
    /// The core's number for this request. Every `transport_changed` about it names the number, so that the
    /// end of an item that was replaced is not taken for the end of its replacement.
    pub play: u64,
    /// A form the device accepts, after any transformer.
    pub form: PlayableForm,
}

pub trait Output {
    fn devices(&mut self) -> Result<Vec<Device>, Error>;
    /// Starts the request, replacing what the device plays. Returns when the device has taken the request, not
    /// when sound comes out; progress is reported with
    /// [`transport_changed`](crate::host_events::HostEvents::transport_changed).
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error>;
    fn stop(&mut self, device: String) -> Result<(), Error>;
}
