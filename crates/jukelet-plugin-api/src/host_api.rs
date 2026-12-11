//! What an integration asks of the host (`interface host-api`, contract 0.17). Each call returns at once with the
//! request's number, new for every request of the instance; the node performs the operation at its next step and
//! answers with [`Integration::answered`](crate::integration::Integration::answered).
//!
//! Whoever reaches the integration's service reaches what it asks, so the node allows an integration only these
//! operations, and performs them as the household's profile (ADR 0013): `surface.press` on a surface that neither
//! asks for a PIN nor shows the station's profiles, `playback.stop`, `station.switch-profile` to a profile that is
//! neither private nor asks for a PIN, and the queries `node.overview`,
//! `station.mode`, `station.profile` and `playback.now-playing`. The last two are refused while a private profile is
//! active on the station or on a station of the output, and `station.profile` leaves private profiles out of those
//! the station offers. Every other operation of the API, also one added later, is answered `permission` with the
//! reason `not-for-integrations`; a name the API does not have, or not of that kind, `validation` with the reason
//! `no-such-operation`; an input that is not the operation's, `validation` with the reason `malformed`. A request
//! made while as many of the instance's requests wait as the host keeps is answered `unavailable` with the reason
//! `too-many-requests`.

use alloc::string::String;

pub trait HostApi {
    /// Asks the command of the API with this name (`playback.stop`), with its input as JSON, as the body of
    /// `POST /api/v1/commands/{name}` carries it.
    fn command(&mut self, name: String, input: String) -> u64;
    /// Asks the query of the API with this name (`playback.now-playing`), with its fields as a JSON object, as the
    /// parameters of `GET /api/v1/queries/{name}` give them.
    fn query(&mut self, name: String, input: String) -> u64;
}
