//! An output: something that plays sound (`interface output`).
//!
//! A device the output does not have is answered with [`Error::DeviceGone`], a form the device does not accept
//! with [`Error::NotSupported`], and so is a volume asked of a device that has none. The output suite of
//! `jukelet-sdk` checks these rules.
//!
//! Devices of one output may play together as a group (contract 0.16, F-SES-7). One of them, the coordinator, plays;
//! the others, its members, sound with it. To the host a group is one device, its coordinator (ADR 0014):
//! [`play`](Output::play), [`stop`](Output::stop), [`pause`](Output::pause), [`resume`](Output::resume) and
//! [`announce`](Output::announce) made for any device of a group act on the whole group as if they were made for the
//! coordinator, and only the coordinator reports the transport, the position and the metadata of a request, also of
//! one made for a member, and what someone else plays on the group. A member reports none of these. A volume stays
//! each device's own: [`volume`](Output::volume), [`set_volume`](Output::set_volume) and
//! [`volume_changed`](crate::host_events::HostEvents::volume_changed) are of the device they name, a member too. A
//! device names only a coordinator that the output lists. An output that does not report groups names no coordinator,
//! and each of its devices is to the host a device of its own.
//!
//! Whenever the groups change, through [`join`](Output::join) and [`leave`](Output::leave) or outside the host, as in
//! a speaker's own app, the output reports [`devices_changed`](crate::host_events::HostEvents::devices_changed)
//! before anything that follows from the change. A change made outside the host is reported as the same change made
//! through `join` or `leave` is, with one case more: when a coordinator leaves its group and a member takes the group
//! over and plays on, what the group plays goes over to that member, the new coordinator. It reports at once, under
//! its own identifier, the state of the group's request and of a clip over it, with their numbers, and reports them
//! from then on; the old coordinator says nothing more of them, not even `stopped`. A host that hears of a request
//! from a device other than the one it made the request for takes the request for moved to that device. What someone
//! else played on the group is reported over (none) by the old coordinator and begun by the new one. If nothing of the
//! group plays on, the old coordinator reports the request `stopped`. When a coordinator goes away, its members name
//! another coordinator or none.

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
    /// Of `services`, those whose items the device plays with an account it holds itself, whatever account a
    /// request names (contract 0.15): a network speaker to which its household added the service. A service the
    /// device plays with the account of the request, as a device that a service's app plays on does, is not listed.
    pub own_accounts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub accepts: AcceptedForms,
    /// Whether the device's volume can be read and set.
    pub volume: bool,
    /// How the device can make an announcement heard (contract 0.7).
    pub announce: AnnounceStrategies,
    /// Whether the device can join a group of this output's devices and leave it, with [`join`](Output::join) and
    /// [`leave`](Output::leave) (contract 0.16).
    pub grouping: bool,
    /// The coordinator of the group the device is a member of, by its identifier (contract 0.16): another device of
    /// this output, which names none itself. None for a device in no group and for the coordinator of one. A device
    /// may be in a group that was made outside the host also when it cannot join and leave one itself.
    pub coordinator: Option<String>,
}

/// The ways a device can make an announcement heard over what it plays (ADR 0021). The core tries them in this order
/// and takes the first that the device declares and that the content playing allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnnounceStrategies {
    /// The device mixes the clip over what it plays, or lowers it, and restores it by itself:
    /// [`announce`](Output::announce).
    pub native_overlay: bool,
    /// The device lowers what it plays, plays the clip on a second channel, and restores the volume:
    /// [`announce`](Output::announce).
    pub duck: bool,
    /// The core ends what the device plays, has it play the clip as a request with [`play`](Output::play), and plays
    /// the item again from where it was.
    pub pause_resume: bool,
    /// The core has the device play the clip as a request with [`play`](Output::play), only while nothing of its
    /// plays.
    pub when_silent: bool,
}

/// A strategy in which the device plays the clip over what it plays by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overlay {
    NativeOverlay,
    Duck,
}

/// A short sound to be heard over what the device plays (contract 0.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    /// The core's number for the clip, which the device's reports about it name, as for a play request.
    pub play: u64,
    /// A form the device accepts.
    pub form: PlayableForm,
    /// What the clip says, for a device that shows what it plays.
    pub title: String,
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
    /// request: when someone else plays on the device, the request is reported `stopped`, and what the other
    /// plays is reported with [`foreign_changed`](crate::host_events::HostEvents::foreign_changed) (contract 0.12).
    pub play: u64,
    /// A form the device accepts, after any transformer.
    pub form: PlayableForm,
    /// The item's title as the household knows it, for a device that shows what it plays.
    pub title: String,
    /// Where to start, in milliseconds from the start of the item: where the listener left it, or 0 (contract 0.4,
    /// D25). A device that cannot start at a position starts at the beginning and seeks there itself; its first
    /// position event for the request says where it really began. Live streams are asked from 0.
    pub start_ms: u64,
    /// The account at the item's source that whoever the request is for hears the item with (contract 0.14), for a
    /// device that plays a service's item with an account; none for a source without accounts. An output that plays
    /// with a sign-in of its own, as a network speaker plays with the account it holds, ignores it.
    pub account: Option<crate::types::AccountId>,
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

/// What a device plays that the host did not start: a session that someone else started on it, as from a service's
/// app on a phone (contract 0.12, F-SES-8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    /// Its transport: `transitioning`, `playing` or `paused`. One that ended is reported as none.
    pub state: Transport,
    /// What the device says it plays, as far as it says.
    pub metadata: NowPlaying,
    /// How far it has played, when the device says.
    pub position: Option<Position>,
}

pub trait Output {
    fn devices(&mut self) -> Result<Vec<Device>, Error>;
    /// Starts the request, replacing what the device plays. Returns when the device has taken the request, not
    /// when sound comes out; progress is reported with
    /// [`transport_changed`](crate::host_events::HostEvents::transport_changed).
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error>;
    /// Ends the device's request and the clip played over it; the device reports each `stopped`. What someone else
    /// plays on the device is left alone, and nothing is said of it: a stop is the host's of its own requests
    /// (contract 0.12).
    fn stop(&mut self, device: String) -> Result<(), Error>;
    /// Pauses what the device plays, so that [`resume`](Self::resume) goes on from where it was. The device reports
    /// `paused` for the request with
    /// [`transport_changed`](crate::host_events::HostEvents::transport_changed), or, for what someone else plays
    /// on it, with [`foreign_changed`](crate::host_events::HostEvents::foreign_changed) (contract 0.12); a device
    /// that plays nothing answers `not-playable`.
    fn pause(&mut self, device: String) -> Result<(), Error>;
    /// Goes on playing what the device paused, its request or what someone else played on it (contract 0.12), and
    /// reports `playing` as [`pause`](Self::pause) reports `paused`; a device that has nothing paused answers
    /// `not-playable`.
    fn resume(&mut self, device: String) -> Result<(), Error>;
    /// Plays the clip over what the device plays, with a strategy the device declared (contract 0.7). The device
    /// reports the clip with [`transport_changed`](crate::host_events::HostEvents::transport_changed) under its
    /// number: `playing` when it is heard, `stopped` when it is over or did not play. What the device played goes on
    /// under its own number, as loud as before, and is not reported stopped. [`stop`](Self::stop) ends the clip too,
    /// which is then reported stopped. A device that declared neither strategy answers [`Error::NotSupported`], as
    /// this default does.
    fn announce(&mut self, device: String, clip: Clip, strategy: Overlay) -> Result<(), Error> {
        let _ = (device, clip, strategy);
        Err(Error::NotSupported)
    }
    /// The device's volume, in per cent of its loudest, whoever plays on it.
    fn volume(&mut self, device: String) -> Result<u8, Error>;
    /// Sets the device's volume, in per cent of its loudest, also while it plays nothing of the host's or what
    /// someone else started; the host sends no more than 100. The device reports
    /// the volume it took with [`volume_changed`](crate::host_events::HostEvents::volume_changed), also when that
    /// is the volume it had.
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error>;
    /// Makes `device` a member of the group of `coordinator` (contract 0.16, F-SES-7): of the group it coordinates, of
    /// the group it is a member of, or of a new group that it coordinates when it is in none. A device that coordinates
    /// a group brings its members along, as a group is one device to the host. A member of another group leaves that
    /// group. What the device played is over: the output reports
    /// [`devices_changed`](crate::host_events::HostEvents::devices_changed), then the device's request and the clip
    /// over it `stopped` and what someone else played on it as none, and from then on the device sounds with the
    /// group. The refusals come first, also where the call would change nothing: either device is answered
    /// [`Error::DeviceGone`] when the output does not have it, and then [`Error::NotSupported`] when it does not
    /// declare `grouping`, nor the coordinator of the group a member named is in; an output none of whose devices
    /// groups answers [`Error::NotSupported`] to every call, as this default does. Otherwise a device asked to join
    /// itself or the group it is in stays as it is, and the call succeeds.
    fn join(&mut self, device: String, coordinator: String) -> Result<(), Error> {
        let _ = (device, coordinator);
        Err(Error::NotSupported)
    }
    /// Takes `device` out of its group (contract 0.16, F-SES-7). A member leaves alone: it plays nothing then, and the
    /// group plays on without it. A coordinator splits its group up: every member leaves, and the coordinator plays on
    /// alone, so that what the group played stays with the coordinator (ADR 0014). The output reports
    /// [`devices_changed`](crate::host_events::HostEvents::devices_changed) when a group changed. The refusals come
    /// first, as for [`join`](Self::join): a device is answered [`Error::DeviceGone`] when the output does not have it,
    /// and then [`Error::NotSupported`] when it does not declare `grouping`, also when it is in no group, as this
    /// default does. Otherwise a device in no group stays as it is, and the call succeeds.
    fn leave(&mut self, device: String) -> Result<(), Error> {
        let _ = device;
        Err(Error::NotSupported)
    }
}
