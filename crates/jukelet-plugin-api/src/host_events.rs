//! What a plugin reports to the host (`interface host-events`). These calls return at once; the core handles
//! them later.
//!
//! The host's side is `Send` (ADR 0042): a host may make each instance on a thread of its own and hand it its sink
//! there, so a sink may be called from another thread than the one that made it. The plugin itself need not be `Send`.

use crate::output::{Foreign, NowPlaying, Position, Transport};
use alloc::string::String;

pub trait HostEvents: Send {
    /// The answer of `devices` has changed: a device arrived, left, changed what it declares, or joined or left a
    /// group (contract 0.16).
    fn devices_changed(&mut self);
    fn key_down(&mut self, device: String, row: u8, column: u8);
    fn key_up(&mut self, device: String, row: u8, column: u8);
    /// The device's transport for the play request with this number.
    fn transport_changed(&mut self, device: String, play: u64, state: Transport);
    /// How far the request with this number has played: when it starts to play, when its position jumps, and
    /// otherwise no more than once a second while it plays.
    fn position_changed(&mut self, device: String, play: u64, position: Position);
    /// What the device says it plays within the request with this number, whenever that changes.
    fn metadata_changed(&mut self, device: String, play: u64, metadata: NowPlaying);
    /// What the device plays that the host did not start (contract 0.12, F-SES-8): when it begins, whenever its
    /// transport or what the device says of it changes, its position no more than once a second while it plays, and
    /// none when it ends. It is reported only while no request of the host's plays or is paused on the device. A
    /// request the host starts takes the device from it, and the host takes it for over then, whether or not none
    /// comes. After [`pause`](crate::output::Output::pause) or [`resume`](crate::output::Output::resume) of it, the
    /// next report answers them: the state asked for, or the one it had when the device did not do it, so a report
    /// sent before either is not sent after it. An output that cannot tell what someone else plays says nothing.
    fn foreign_changed(&mut self, device: String, playing: Option<Foreign>);
    /// The device's volume, in per cent of its loudest: after every
    /// [`set_volume`](crate::output::Output::set_volume), and whenever it changed in another way, such as by the
    /// device's own buttons.
    fn volume_changed(&mut self, device: String, percent: u8);
}
