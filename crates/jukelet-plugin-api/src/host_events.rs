//! What a plugin reports to the host (`interface host-events`). These calls return at once; the core handles
//! them later.

use crate::output::Transport;
use alloc::string::String;

pub trait HostEvents {
    /// The answer of `devices` has changed: a device arrived, left or changed what it declares.
    fn devices_changed(&mut self);
    fn key_down(&mut self, device: String, row: u8, column: u8);
    fn key_up(&mut self, device: String, row: u8, column: u8);
    /// The device's transport for the play request with this number.
    fn transport_changed(&mut self, device: String, play: u64, state: Transport);
}
