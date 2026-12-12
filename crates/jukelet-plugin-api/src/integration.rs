//! An integration (`interface integration`, contract 0.17, F-ACT-12): a plugin with no devices that follows what the
//! node does and asks it to act, as a bridge to a home automation system does. It speaks the application API
//! (ADR 0007): it is handed the events of the API's stream and asks the API's commands and queries by their names,
//! with the API's JSON, through [`HostApi`](crate::host_api::HostApi). The host calls it only on the node's thread,
//! one call at a time.

use alloc::string::String;

pub trait Integration {
    /// Something changed: an event of the API's stream, as the JSON the stream carries in a message's `event`, with the
    /// new state in full. A new instance is handed first the state the node last reported of every surface, output and
    /// station, one event each, and then every change, in the order the node made them. The events are not filtered: a
    /// private profile that becomes active, and what plays while it is or for it, are handed as a client of the stream
    /// gets them, and a plugin that passes the node's state on leaves out what names a private profile (NF-PRIV-1). An
    /// event of a kind the plugin does not know is passed over, as the API adds kinds within its major version.
    fn changed(&mut self, event: String);
    /// The answer to the request of [`HostApi`](crate::host_api::HostApi) with this number: the operation's output
    /// as JSON (`null` for a command that returns nothing), or the API's error as JSON, with its `kind`, `message`
    /// and `reason`. Every request is answered once, at a later call than the one that asked it; a number the plugin
    /// does not know is passed over.
    fn answered(&mut self, request: u64, answer: Result<String, String>);
    /// The plugin's turn to do what it has to, as to pass on what its service sent: called on the node's thread at
    /// each step of the node, many times a second. A plugin with nothing to do returns at once, as this default
    /// does; a call that waits holds the node.
    fn poll(&mut self) {}
}
