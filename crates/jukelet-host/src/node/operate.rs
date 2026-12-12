//! The operations of the API by their names, with their input and output as JSON: what an integration asks through
//! the plugin contract (contract 0.17). The HTTP server reads each operation's input itself, from a command's body or
//! a query's parameters; both end in the same methods of the node.

use super::{Node, api, output_key};
use crate::caller::Caller;
use jukelet_api::account::{BeginSignIn, FinishSignIn, Notices, SignOut};
use jukelet_api::audit;
use jukelet_api::behaviour::Explain;
use jukelet_api::config::{Change, Overrides, Schema as ConfigSchema};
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
use jukelet_api::{Kind, Operation};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::screen::ScreenId;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The operations an integration may ask: a press on a surface that does not ask for a PIN, playback control, a
/// switch between public profiles that ask for no PIN, and the queries of a station's state, which show nothing of a
/// private profile. Whoever reaches an integration's service reaches these, as anyone with access to a home automation
/// system's broker; every other name, an operation of the API or not, also one added later, is refused to an
/// integration until it is added here.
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

/// What an integration is answered of a station whose active profile is private, or of an output that plays a private
/// profile's session: the same, whichever profile and station or output it is, so that it names nothing (F-PRF-3,
/// NF-PRIV-1).
fn not_shown() -> Error {
    Error {
        kind: ErrorKind::Permission,
        message: "not shown to an integration now".into(),
        reason: Some("not-shown".into()),
    }
}

impl Node {
    /// Performs the operation of the API with this name and kind for the integration `integration`, with its input
    /// as JSON, as [`Caller::integration`]; the answer is the operation's output as JSON, `null` for a command that
    /// returns nothing, or the API's error. A name that is not one of [`FOR_INTEGRATIONS`] is refused with
    /// `permission`, and so is a switch to a profile that asks for a PIN. A private profile is not shown: a switch to
    /// one is refused as one to a profile the household does not have, and a station whose active profile is private,
    /// or an output that plays a private profile's session, is answered [`not_shown`].
    pub fn operate_for_integration(
        &mut self,
        integration: &ConfigKey,
        kind: Kind,
        name: &str,
        input: &str,
    ) -> Result<Value, Error> {
        let caller = Caller::integration(integration.clone());
        if !FOR_INTEGRATIONS.contains(&(kind, name)) {
            return Err(not_for_integrations(format!(
                "an integration may not ask '{name}'"
            )));
        }
        match (kind, name) {
            (Kind::Command, Press::NAME) => {
                let press: Press = read(input)?;
                // A PIN is entered on the surface by the person who knows it (ADR 0023: a confirmation by the caller
                // itself does not count). The screen that asks for it is the one `surface.screen` names
                // `@pin/<profile>`; where the node cannot say what the surface shows, nothing is pressed on it. No
                // other key makes a private profile active: the configuration lets no key, gesture or scene switch to
                // one, and the station's profiles do not offer one (F-PRF-3).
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
                    Ok(_) => self.press(&caller, &press).map(json),
                    Err(error) => Err(error),
                }
            }
            (Kind::Command, SwitchProfile::NAME) => {
                let switch: SwitchProfile = read(input)?;
                self.station(&switch.station)?;
                // A station is not taken out of a private profile either, which a device may not leave unless the
                // profile allows it, and whose being active is not shown.
                if self.private_active(&switch.station) {
                    return Err(not_shown());
                }
                let profile = self.core.profile(&switch.profile);
                if profile.is_some_and(|profile| profile.private) {
                    return Err(api::not_selectable(&switch));
                }
                if profile.is_some_and(|profile| profile.pin) {
                    return Err(not_for_integrations(format!(
                        "the profile '{}' asks for its PIN, and an integration may not switch to it",
                        switch.profile
                    )));
                }
                self.switch_profile(&caller, &switch).map(json)
            }
            (Kind::Query, Profile::NAME) => {
                let query: Profile = read(input)?;
                // The station offers no private profile, so only the active one can be private. The core says which
                // it is: the answer names it `private` to a caller that may not see it.
                let profiles = self.station_profile(&caller, &query)?;
                if self.private_active(&query.station) {
                    return Err(not_shown());
                }
                Ok(json(profiles))
            }
            (Kind::Query, NowPlaying::NAME) => {
                let query: NowPlaying = read(input)?;
                let playing = self.now_playing(&caller, &query)?;
                // A private profile's session plays on after its station has left the profile: its owner is checked
                // apart from the profiles active on the output's stations. The core says whose it is: the answer names
                // a private owner `private` to a caller that may not see it.
                let owner = self
                    .core
                    .session(&query.output)
                    .map(|session| session.owner);
                let private_there = (self.config.stations.iter())
                    .filter(|station| {
                        output_key(&station.output, &station.device).as_ref() == Some(&query.output)
                    })
                    .any(|station| self.private_active(&station.key));
                // An owner the household no longer has counts as private: nothing says it was not.
                if private_there || owner.is_some_and(|owner| self.may_be_private(&owner)) {
                    return Err(not_shown());
                }
                Ok(json(playing))
            }
            _ => self.operate(&caller, kind, name, input),
        }
    }

    /// Whether the active profile of the station `station` is private.
    fn private_active(&self, station: &ConfigKey) -> bool {
        (self.core.active_profile(station)).is_some_and(|profile| profile.private)
    }

    /// Performs the operation of the API with this name and kind, with its input as JSON, as `caller` asked for it;
    /// the answer is the operation's output as JSON, `null` for a command that returns nothing, or the API's error. A
    /// name the API does not have, or not of that kind, is refused as the HTTP server refuses it. The operations of
    /// users, of sessions and of the setup are not among them: the server performs those with what it keeps of users.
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
            (Kind::Query, ConfigSchema::NAME) => self.config_schema(caller, &read(input)?),
            (Kind::Query, Explain::NAME) => self.explain(caller, &read(input)?).map(json),
            (Kind::Query, rules::Explain::NAME) => {
                self.explain_rules(caller, &read(input)?).map(json)
            }
            (Kind::Query, rules::Log::NAME) => self.rules_log(caller, &read(input)?).map(json),
            (Kind::Query, Compatibility::NAME) => {
                read::<Compatibility>(input)?;
                self.compatibility(caller).map(json)
            }
            (Kind::Query, Overview::NAME) => {
                read::<Overview>(input)?;
                self.overview(caller).map(json)
            }
            (Kind::Query, audit::Log::NAME) => self.audit_log(caller, &read(input)?).map(json),
            (Kind::Query, history::List::NAME) => {
                self.history_list(caller, &read(input)?).map(json)
            }
            (Kind::Query, Notices::NAME) => {
                read::<Notices>(input)?;
                self.account_notices(caller).map(json)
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
