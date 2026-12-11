//! What an integration asks of the host (`interface host-api`, contract 0.17). Each call returns at once with the
//! request's number, new for every request of the instance; the node performs the operation at its next step and
//! answers with [`Integration::answered`](crate::integration::Integration::answered).
//!
//! The node performs them for the integration as the household's profile: it may control playback and read what any
//! client of the API may, and may not make a private profile active, lift a restriction or read history (ADR 0013).
//! A command or query of the configuration, of the accounts of sources, of users or of the node's setup (`config.*`,
//! `account.*`, `user.*`, `setup.*`) is answered `permission`; a name the API does not have, or not of that kind, `validation`, with the reason
//! `no-such-operation`; an input that is not the operation's, `validation`, with the reason `malformed`.

use alloc::string::String;

pub trait HostApi {
    /// Asks the command of the API with this name (`playback.stop`), with its input as JSON, as the body of
    /// `POST /api/v1/commands/{name}` carries it.
    fn command(&mut self, name: String, input: String) -> u64;
    /// Asks the query of the API with this name (`playback.now-playing`), with its fields as a JSON object, as the
    /// parameters of `GET /api/v1/queries/{name}` give them.
    fn query(&mut self, name: String, input: String) -> u64;
}
