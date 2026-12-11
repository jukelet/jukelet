//! The operations of the API by their names, with their input and output as JSON: what an integration asks through
//! the plugin contract (contract 0.17). The HTTP server reads each operation's input itself, from a command's body or
//! a query's parameters; both end in the same methods of the node.

use super::Node;
use crate::caller::Caller;
use jukelet_api::Kind;
use jukelet_api::Operation;
use jukelet_api::account::{BeginSignIn, FinishSignIn, Notices, SignOut};
use jukelet_api::behaviour::Explain;
use jukelet_api::config::{Change, Overrides};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::favourite::{Favourites, SetFavourite};
use jukelet_api::node::{Compatibility, Overview};
use jukelet_api::playback::{NowPlaying, Stop};
use jukelet_api::rules;
use jukelet_api::screen::Users;
use jukelet_api::search::Search;
use jukelet_api::series::{Entries, Finish, Refresh, Restart, StepBack};
use jukelet_api::station::{Blocked, Mode, Profile, StartMode, StopMode, SwitchProfile};
use jukelet_api::surface::{Press, Screen};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The namespaces of the operations an integration may not ask: those of the configuration, of the accounts of
/// sources, of users and of the node's setup, which are the administrator's (ADR 0013, ADR 0023). Not all of their
/// handlers check a grant, and an integration acts for whoever reaches its service, so the node refuses them to an
/// integration here.
const NOT_FOR_INTEGRATIONS: [&str; 4] = ["config.", "account.", "user.", "setup."];

impl Node {
    /// Performs the operation of the API with this name and kind for an integration, with its input as JSON, as
    /// [`Caller::integration`]; the answer is the operation's output as JSON, `null` for a command that returns
    /// nothing, or the API's error.
    pub fn operate_for_integration(
        &mut self,
        kind: Kind,
        name: &str,
        input: &str,
    ) -> Result<Value, Error> {
        if (NOT_FOR_INTEGRATIONS.iter()).any(|namespace| name.starts_with(namespace)) {
            return Err(Error {
                kind: ErrorKind::Permission,
                message: format!("an integration may not ask '{name}'"),
                reason: Some("not-for-integrations".into()),
            });
        }
        self.operate(&Caller::integration(), kind, name, input)
    }

    /// Performs the operation of the API with this name and kind, with its input as JSON, as `caller` asked for it;
    /// the answer is the operation's output as JSON, `null` for a command that returns nothing, or the API's error. A
    /// name the API does not have, or not of that kind, is refused as the HTTP server refuses it. The operations of
    /// users and of the setup are not among them: the server performs those with what it keeps of users.
    pub fn operate(
        &mut self,
        caller: &Caller,
        kind: Kind,
        name: &str,
        input: &str,
    ) -> Result<Value, Error> {
        match (kind, name) {
            (Kind::Command, Press::NAME) => self.press(caller, &read(input)?).map(json),
            (Kind::Command, Change::NAME) => {
                self.change_configuration(caller, &read(input)?).map(json)
            }
            (Kind::Command, Stop::NAME) => self.stop(caller, &read(input)?).map(json),
            (Kind::Command, rules::Reset::NAME) => {
                self.reset_counter(caller, &read(input)?).map(json)
            }
            (Kind::Command, SetFavourite::NAME) => {
                self.set_favourite(caller, &read(input)?).map(json)
            }
            (Kind::Command, Finish::NAME) => self.finish_progress(caller, &read(input)?).map(json),
            (Kind::Command, StepBack::NAME) => {
                self.step_back_series(caller, &read(input)?).map(json)
            }
            (Kind::Command, Restart::NAME) => self.restart_series(caller, &read(input)?).map(json),
            (Kind::Command, Refresh::NAME) => self.refresh_series(caller, &read(input)?).map(json),
            (Kind::Command, SwitchProfile::NAME) => {
                self.switch_profile(caller, &read(input)?).map(json)
            }
            (Kind::Command, StartMode::NAME) => self.start_mode(caller, &read(input)?).map(json),
            (Kind::Command, StopMode::NAME) => self.stop_mode(caller, &read(input)?).map(json),
            (Kind::Command, BeginSignIn::NAME) => {
                self.begin_sign_in(caller, &read(input)?).map(json)
            }
            (Kind::Command, SignOut::NAME) => self.sign_out(caller, &read(input)?).map(json),
            (Kind::Command, FinishSignIn::NAME) => {
                self.finish_sign_in(caller, &read(input)?).map(json)
            }
            (Kind::Query, Screen::NAME) => self.screen(caller, &read(input)?).map(json),
            (Kind::Query, NowPlaying::NAME) => self.now_playing(caller, &read(input)?).map(json),
            (Kind::Query, Profile::NAME) => self.station_profile(caller, &read(input)?).map(json),
            (Kind::Query, Mode::NAME) => self.station_mode(caller, &read(input)?).map(json),
            (Kind::Query, Blocked::NAME) => self.station_blocked(caller, &read(input)?).map(json),
            (Kind::Query, Favourites::NAME) => self.favourites(caller, &read(input)?).map(json),
            (Kind::Query, Search::NAME) => self.search(caller, &read(input)?).map(json),
            (Kind::Query, Entries::NAME) => self.series_entries(caller, &read(input)?).map(json),
            (Kind::Query, Users::NAME) => self.screen_users(caller, &read(input)?).map(json),
            (Kind::Query, Overrides::NAME) => {
                read::<Overrides>(input)?;
                self.overrides(caller).map(json)
            }
            (Kind::Query, Explain::NAME) => self.explain(caller, &read(input)?).map(json),
            (Kind::Query, rules::Explain::NAME) => {
                self.explain_rules(caller, &read(input)?).map(json)
            }
            (Kind::Query, rules::Log::NAME) => self.rules_log(caller, &read(input)?).map(json),
            (Kind::Query, Compatibility::NAME) => {
                read::<Compatibility>(input)?;
                Ok(json(self.compatibility(caller)))
            }
            (Kind::Query, Overview::NAME) => {
                read::<Overview>(input)?;
                Ok(json(self.overview(caller)))
            }
            (Kind::Query, Notices::NAME) => {
                read::<Notices>(input)?;
                Ok(json(self.account_notices(caller)))
            }
            (kind, name) => Err(Error {
                kind: ErrorKind::Validation,
                message: match kind {
                    Kind::Command => format!("there is no command '{name}'"),
                    Kind::Query => format!("there is no query '{name}'"),
                },
                reason: Some("no-such-operation".into()),
            }),
        }
    }
}

/// The input of an operation, read from its JSON.
fn read<T: DeserializeOwned>(input: &str) -> Result<T, Error> {
    serde_json::from_str(input).map_err(|error| Error {
        kind: ErrorKind::Validation,
        message: error.to_string(),
        reason: Some("malformed".into()),
    })
}

/// An operation's output as JSON.
fn json(output: impl Serialize) -> Value {
    serde_json::to_value(output).unwrap_or(Value::Null)
}
