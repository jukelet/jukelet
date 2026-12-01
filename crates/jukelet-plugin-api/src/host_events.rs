//! What a plugin reports to the host (`interface host-events`). These calls return at once; the core handles
//! them later.

use crate::output::{NowPlaying, Position, Transport};
use alloc::string::String;

pub trait HostEvents {
    /// The answer of `devices` has changed: a device arrived, left or changed what it declares.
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
    /// The device's volume, in per cent of its loudest: after every
    /// [`set_volume`](crate::output::Output::set_volume), and whenever it changed in another way, such as by the
    /// device's own buttons.
    fn volume_changed(&mut self, device: String, percent: u8);
}
