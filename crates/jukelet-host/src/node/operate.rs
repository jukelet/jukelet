//! The operations of the API by their names, with their input and output as JSON: what an integration asks through
//! the plugin contract (contract 0.17). The HTTP server reads each operation's input itself, from a command's body or
//! a query's parameters; both end in the same methods of the node.

use super::{Node, output_key};
use crate::caller::Caller;
use jukelet_api::account::{BeginSignIn, FinishSignIn, Notices, SignOut};
use jukelet_api::audit;
use jukelet_api::behaviour::Explain;
use jukelet_api::config::{Change, Overrides};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::favourite::{Favourites, SetFavourite};
use jukelet_api::history;
use jukelet_api::node::{Compatibility, Overview};
use jukelet_api::playback::{NowPlaying, Stop};
use jukelet_api::rules;
use jukelet_api::screen::Users;
use jukelet_api::search::Search;
use jukelet_api::series::{Entries, Finish, Refresh, Restart, StepBack};
use jukelet_api::station::{Blocked, Mode, Profile, StartMode, StopMode, SwitchProfile};
use jukelet_api::surface::{Press, Screen};
use jukelet_api::{Kind, Operation, document};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::screen::ScreenId;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeSet;

/// The operations an integration may ask: a press on a surface that neither asks for a PIN nor shows the station's
/// profiles, playback control, a switch to a profile that is neither private nor asks for a PIN, and the queries of
/// a station's state that show nothing of a private profile.
/// Whoever reaches an integration's service reaches these, as anyone with access to a home automation system's broker;
/// every other operation of the API, also one added later, is refused to an integration until it is added here.
const FOR_INTEGRATIONS: [(Kind, &str); 7] = [
    (Kind::Command, Press::NAME),
    (Kind::Command, Stop::NAME),
    (Kind::Command, SwitchProfile::NAME),
    (Kind::Query, Overview::NAME),
    (Kind::Query, Profile::NAME),
    (Kind::Query, Mode::NAME),
    (Kind::Query, NowPlaying::NAME),
];

/// The refusal of what an integration may not ask.
fn not_for_integrations(message: String) -> Error {
    Error {
        kind: ErrorKind::Permission,
        message,
        reason: Some("not-for-integrations".into()),
    }
}

impl Node {
    /// Performs the operation of the API with this name and kind for the integration `integration`, with its input
    /// as JSON, as [`Caller::integration`]; the answer is the operation's output as JSON, `null` for a command that
    /// returns nothing, or the API's error. An operation that is not one of [`FOR_INTEGRATIONS`] is refused with
    /// `permission`, and so is a switch to a private profile or one that asks for a PIN, and a query of a station or
    /// an output where a private profile is active.
    pub fn operate_for_integration(
        &mut self,
        integration: &ConfigKey,
        kind: Kind,
        name: &str,
        input: &str,
    ) -> Result<Value, Error> {
        let caller = Caller::integration(integration.clone());
        if !FOR_INTEGRATIONS.contains(&(kind, name)) {
            if document::names().contains(&(name, kind)) {
                return Err(not_for_integrations(format!(
                    "an integration may not ask '{name}'"
                )));
            }
            // A name the API does not have, or not of that kind, is refused as for anyone.
            return self.operate(&caller, kind, name, input);
        }
        match (kind, name) {
            (Kind::Command, Press::NAME) => {
                let press: Press = read(input)?;
                // A PIN is entered on the surface by the person who knows it (ADR 0023: a confirmation by the caller
                // itself does not count), and a profile is chosen through `station.switch-profile`, which checks it.
                // The screen that asks for a PIN is the one `surface.screen` names `@pin/<profile>`; where the node
                // cannot say what the surface shows, nothing is pressed on it.
                let shows = (self.screen(
                    &caller,
                    &Screen {
                        surface: press.surface.clone(),
                    },
                ))
                .map(|shown| shown.screen);
                match shows {
                    Ok(ScreenId::Pin(_)) => Err(not_for_integrations(format!(
                        "the surface '{}' asks for a PIN, and an integration may not press its keys",
                        press.surface
                    ))),
                    Ok(ScreenId::Profiles) => Err(not_for_integrations(format!(
                        "the surface '{}' shows the station's profiles, and an integration may not press its keys: \
                         it switches with `station.switch-profile`",
                        press.surface
                    ))),
                    Ok(_) => self.press(&caller, &press).map(json),
                    Err(error) => Err(error),
                }
            }
            (Kind::Command, SwitchProfile::NAME) => {
                let switch: SwitchProfile = read(input)?;
                let profiles = self.core.profiles(&switch.station);
                if (profiles.and_then(|profiles| profiles.get(&switch.profile)))
                    .is_some_and(|profile| profile.pin)
                {
                    return Err(not_for_integrations(format!(
                        "the profile '{}' asks for its PIN, and an integration may not switch to it",
                        switch.profile
                    )));
                }
                if self.private_profiles()?.contains(&switch.profile) {
                    return Err(not_for_integrations(format!(
                        "the profile '{}' is private, and an integration may not switch to it",
                        switch.profile
                    )));
                }
                self.switch_profile(&caller, &switch).map(json)
            }
            (Kind::Query, Profile::NAME) => {
                let query: Profile = read(input)?;
                let mut profiles = self.station_profile(&caller, &query)?;
                let private = self.private_profiles()?;
                if private.contains(&profiles.active.key) {
                    return Err(not_for_integrations(format!(
                        "a private profile is active on the station '{}'",
                        query.station
                    )));
                }
                (profiles.selectable).retain(|profile| !private.contains(&profile.key));
                Ok(json(profiles))
            }
            (Kind::Query, NowPlaying::NAME) => {
                let query: NowPlaying = read(input)?;
                let private = self.private_profiles()?;
                let on_output = (self.config.stations.iter())
                    .filter(|station| {
                        output_key(&station.output, &station.device).as_ref() == Some(&query.output)
                    })
                    .filter_map(|station| self.core.active_profile(&station.key));
                if on_output
                    .into_iter()
                    .any(|profile| private.contains(&profile.key))
                {
                    return Err(not_for_integrations(format!(
                        "a private profile is active on a station of the output '{}'",
                        query.output
                    )));
                }
                self.now_playing(&caller, &query).map(json)
            }
            _ => self.operate(&caller, kind, name, input),
        }
    }

    /// The private profiles: the users' own (ADR 0013). When the users cannot be read, the node cannot tell which
    /// profiles are private, and refuses what would need it.
    fn private_profiles(&self) -> Result<BTreeSet<ConfigKey>, Error> {
        let users = self.users.list().map_err(|refused| Error {
            kind: ErrorKind::Unavailable,
            message: format!("the node cannot tell which profiles are private: {refused}"),
            reason: Some("users-unreadable".into()),
        })?;
        Ok((users.into_iter())
            .flat_map(|user| user.own_profiles)
            .collect())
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
            (Kind::Query, audit::Log::NAME) => self.audit_log(caller, &read(input)?).map(json),
            (Kind::Query, history::List::NAME) => {
                self.history_list(caller, &read(input)?).map(json)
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
