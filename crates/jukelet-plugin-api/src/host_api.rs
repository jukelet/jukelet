//! What an integration asks of the host (`interface host-api`, contract 0.17). Each call returns at once with the
//! request's number, new for every request of the instance; the node performs the operation at its next step and
//! answers with [`Integration::answered`](crate::integration::Integration::answered).
//!
//! Whoever reaches the integration's service reaches what it asks, so the node allows an integration only these
//! operations, and performs them as the household's profile (ADR 0013): `surface.press` on a surface that does not ask
//! for a PIN, `playback.stop`, `station.switch-profile` between public profiles that ask for no PIN, and the queries
//! `node.overview`, `station.mode`, `station.profile` and `playback.now-playing`. Every other name, an operation of the
//! API or not, also one added later, is answered `permission` with the reason `not-for-integrations`; a switch to a
//! profile that asks for its PIN is answered so too. A private profile is not shown: a switch to one is answered as one
//! to a profile the household does not have (`validation`, `not-selectable`), and `station.profile` of a station whose
//! active profile is private, `playback.now-playing` of an output that plays a private profile's session or has such a
//! station, a switch of such a station and a press on a surface whose screen it is shown as `private` are all
//! answered the same, `permission` with the reason `not-shown`. An input that is not the operation's is answered
//! `validation` with the reason `malformed`. A request made while as many of the instance's requests wait as the host
//! keeps is answered `unavailable` with the reason `too-many-requests`.

use alloc::string::String;

/// The host's side is `Send`, as its side of [`HostEvents`](crate::host_events::HostEvents) is (ADR 0042).
pub trait HostApi: Send {
    /// Asks the command of the API with this name (`playback.stop`), with its input as JSON, as the body of
    /// `POST /api/v1/commands/{name}` carries it.
    fn command(&mut self, name: String, input: String) -> u64;
    /// Asks the query of the API with this name (`playback.now-playing`), with its fields as a JSON object, as the
    /// parameters of `GET /api/v1/queries/{name}` give them.
    fn query(&mut self, name: String, input: String) -> u64;
}
