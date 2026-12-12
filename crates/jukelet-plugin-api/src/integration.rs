//! An integration (`interface integration`, contract 0.17, F-ACT-12): a plugin with no devices that follows what the
//! node does and asks it to act, as a bridge to a home automation system does. It speaks the application API
//! (ADR 0007): it is handed the events of the API's stream and asks the API's commands and queries by their names,
//! with the API's JSON, through [`HostApi`](crate::host_api::HostApi). The host calls it one call at a time, always
//! from the same thread: Jukelet's program makes each instance on a thread of its own and calls it there, and a host
//! without threads calls it on the node's. The node waits for each call; where the host gives it a deadline, a call
//! that does not return by then fails the instance, as a panic does (ADR 0042).

use alloc::string::String;

pub trait Integration {
    /// Something changed: an event of the API's stream, as the JSON the stream carries in a message's `event`, with the
    /// new state in full. A new instance is handed first what it is shown of every surface, output and station, one
    /// event each, and then each of them again whenever what it is shown of it changes, as the node is at the end of a
    /// step, so that a state that lasted less than a step may not reach it. A private profile is not shown (NF-PRIV-1,
    /// C-04): where an event would name it, it reads `private`; an output with a station in one, or that plays its
    /// session, is handed how it plays, with the item `itm_00000000000000000000000000`, the title and the owner
    /// `private` and no stream; and a surface of such a station shows a screen `private` with as many keys, each
    /// without image, label or state. A plugin that passes the node's state on passes on what it is handed. An event of
    /// a kind the plugin does not know is passed over, as the API adds kinds within its major version.
    fn changed(&mut self, event: String);
    /// The answer to the request of [`HostApi`](crate::host_api::HostApi) with this number: the operation's output
    /// as JSON (`null` for a command that returns nothing), or the API's error as JSON, with its `kind`, `message`
    /// and `reason`. Every request is answered once, at a later call than the one that asked it; a number the plugin
    /// does not know is passed over.
    fn answered(&mut self, request: u64, answer: Result<String, String>);
    /// The plugin's turn to do what it has to, as to pass on what its service sent: called at each step of the node,
    /// many times a second. A plugin with nothing to do returns at once, as this default does; a call that waits
    /// holds the node, and one that does not return within a deadline of the host fails the instance.
    fn poll(&mut self) {}
}
