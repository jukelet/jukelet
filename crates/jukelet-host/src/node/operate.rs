//! The operations of the API by their names, with their input and output as JSON: what an integration asks through
//! the plugin contract (contract 0.17). The HTTP server reads each operation's input itself, from a command's body or
//! a query's parameters; both end in the same methods of the node.

use super::{Node, api};
use crate::caller::Caller;
use jukelet_api::account::{BeginSignIn, CompleteSignIn, FinishSignIn, Notices, SignOut};
use jukelet_api::audit;
use jukelet_api::behaviour::{ClearBehaviour, Explain, SetBehaviour};
use jukelet_api::config::{
    Change, Get as ConfigGet, History as ConfigHistory, HistoryDelete as ConfigHistoryDelete,
    Overrides, Restore as ConfigRestore, Revert as ConfigRevert, Schema as ConfigSchema,
    Undo as ConfigUndo,
};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::favourite::{Favourites, SetFavourite};
use jukelet_api::history;
use jukelet_api::node::{ClearStateReplaced, Compatibility, Devices, Overview, RestartPlugin};
use jukelet_api::playback::{Next, NowPlaying, Pause, Play, Previous, Resume, SetVolume, Stop};
use jukelet_api::rules;
use jukelet_api::screen::{
    CreateScreen, GetScreen, ListScreens, RemoveScreen, UpdateScreen, Users,
};
use jukelet_api::search::Search;
use jukelet_api::series::{Entries, Finish, Refresh, Restart, StepBack};
use jukelet_api::station::{Blocked, Mode, Profile, StartMode, StopMode, SwitchProfile};
use jukelet_api::surface::{Press, Screen};
use jukelet_api::tile::{
    AddTile, BindTile, HideTile, MoveTile, RemoveTile, ShowTile, UnbindTile, UpdateTile,
};
use jukelet_api::tree::ListTree;
use jukelet_api::{Kind, Operation};
use jukelet_api::{collection, item, profile, rule};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::screen::ScreenId;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The operations an integration may ask: a press on a surface that does not ask for a PIN, playback control as the
/// station's keys control it (an item a key stands for, play and pause, next and previous, the volume), a scene run as
/// a key runs it, a switch between public profiles that ask for no PIN, and the queries of a
/// station's state, which show nothing of a private profile. Whoever reaches an integration's service reaches these,
/// as anyone with access to a home automation system's broker; every other name, an operation of the API or not, also
/// one added later, is refused to an integration until it is added here.
const FOR_INTEGRATIONS: [(Kind, &str); 14] = [
    (Kind::Command, Press::NAME),
    (Kind::Command, Stop::NAME),
    (Kind::Command, Play::NAME),
    (Kind::Command, Pause::NAME),
    (Kind::Command, Resume::NAME),
    (Kind::Command, Next::NAME),
    (Kind::Command, Previous::NAME),
    (Kind::Command, SetVolume::NAME),
    (Kind::Command, rules::RunScene::NAME),
    (Kind::Command, SwitchProfile::NAME),
    (Kind::Query, Overview::NAME),
    (Kind::Query, Profile::NAME),
    (Kind::Query, Mode::NAME),
    (Kind::Query, NowPlaying::NAME),
];

/// The output a command of playback acts on, read from its input whatever else it names, so that the integration's
/// guard sees it before the operation reads the rest.
#[derive(serde::Deserialize)]
struct OnOutput {
    output: ConfigKey,
}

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
    /// an output that plays a private profile's session and a surface whose screen the integration is not shown
    /// ([`surface_shown`](Self::surface_shown)) are answered [`not_shown`]; so are the volume of an output it is not
    /// shown and a scene on a station it is not shown ([`station_shown`](Self::station_shown)), as a press there is.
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
                let shows = self.screen(
                    &caller,
                    &Screen {
                        surface: press.surface.clone(),
                    },
                )?;
                // A surface whose screen the integration is not shown, as while its station listens as a private
                // profile, is not pressed either: the press would act for that profile.
                if self.surface_shown(&press.surface, &shows) != Some(true) {
                    return Err(not_shown());
                }
                match shows.screen {
                    ScreenId::Pin(_) => Err(not_for_integrations(format!(
                        "the surface '{}' asks for a PIN, and an integration may not press its keys",
                        press.surface
                    ))),
                    _ => self.press(&caller, &press).map(json),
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
            (Kind::Command, SetVolume::NAME) => {
                let set: SetVolume = read(input)?;
                // The volume of an output the integration is not shown is not set either, as the keys of its station
                // are not pressed: one above the ceiling of a private profile would be set to it, and tell it.
                if let Some(now) = self.playing.get(&set.output)
                    && !self.playback_shown(&set.output, now.as_ref())
                {
                    return Err(not_shown());
                }
                self.set_output_volume(&caller, &set).map(json)
            }
            (
                Kind::Command,
                Play::NAME | Pause::NAME | Resume::NAME | Next::NAME | Previous::NAME,
            ) => {
                let output: OnOutput = read(input)?;
                // Each acts for the station's active profile on what plays there, as a key of the station does, and is
                // not made where a press would not be: while a private profile listens there, or its session plays on
                // the output.
                // Every station on the output is shown, whichever of them the call would act on.
                let stations: Vec<ConfigKey> = self
                    .core
                    .stations_of_output(&output.output)
                    .cloned()
                    .collect();
                let shown = stations.iter().all(|station| self.station_shown(station));
                if let Some(now) = self.playing.get(&output.output)
                    && !(shown && self.playback_shown(&output.output, now.as_ref()))
                {
                    return Err(not_shown());
                }
                // A going on plays again what the output let go of while it held it paused, for that session's owner,
                // though nothing plays: it is not made for an owner that may be private. Nothing else brings that
                // session back, so nothing else is refused for it.
                if name == Resume::NAME
                    && (self.core.left_owner(&output.output))
                        .is_some_and(|owner| self.may_be_private(owner))
                {
                    return Err(not_shown());
                }
                self.operate(&caller, kind, name, input)
            }
            (Kind::Command, rules::RunScene::NAME) => {
                let run: rules::RunScene = read(input)?;
                self.station(&run.station)?;
                // A scene acts for the station's active profile, as a press does, and is not run where a press would
                // not be: while a private profile listens, or its session plays on after the station left it.
                if !self.station_shown(&run.station) {
                    return Err(not_shown());
                }
                self.run_scene(&caller, &run).map(json)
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
                // A private profile's session plays on after its station has left the profile, and an owner the
                // household no longer has counts as private: the rule of what an integration is shown says both.
                if !self.playback_shown(&query.output, playing.now.as_ref()) {
                    return Err(not_shown());
                }
                // What the output let go of while it held it paused is named only where its owner is not private.
                let mut playing = playing;
                if (playing.left_owner.as_ref()).is_some_and(|owner| self.may_be_private(owner)) {
                    playing.left_owner = None;
                }
                Ok(json(playing))
            }
            _ => self.operate(&caller, kind, name, input),
        }
    }

    /// Whether the active profile of the station `station` is private.
    pub(super) fn private_active(&self, station: &ConfigKey) -> bool {
        (self.core.active_profile(station)).is_some_and(|profile| profile.private)
    }

    /// [`Self::operate`], asked for an assistant over MCP where `assistant` says so (`jukelet-via: mcp`): a command
    /// that edits the documents then withholds from its answer, and keeps as the step is made, what `config.get`
    /// withholds from an assistant, every profile no station offers among the hidden ones, and says
    /// `judged-for-assistant`.
    pub fn operate_as(
        &mut self,
        caller: &Caller,
        kind: Kind,
        name: &str,
        input: &str,
        assistant: bool,
    ) -> Result<Value, Error> {
        self.as_assistant(assistant, |node| node.operate(caller, kind, name, input))
    }

    /// `make` asked for an assistant over MCP where `assistant` says so (`jukelet-via: mcp`), as
    /// [`Self::operate_as`] asks an operation: a step it makes keeps what `config.get` withholds from an assistant.
    pub fn as_assistant<T>(&mut self, assistant: bool, make: impl FnOnce(&mut Self) -> T) -> T {
        let before = std::mem::replace(&mut self.for_assistant, assistant);
        let made = make(self);
        self.for_assistant = before;
        made
    }

    /// Performs the operation of the API with this name and kind, with its input as JSON, as `caller` asked for it;
    /// the answer is the operation's output as JSON, `null` for a command that returns nothing, or the API's error. A
    /// name the API does not have, or not of that kind, is refused as the HTTP server refuses it. The operations of
    /// users and their tokens, of sessions and of the setup are not among them: the server performs those with what it
    /// keeps of users.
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
            (Kind::Command, ConfigUndo::NAME) => self.config_undo(caller, &read(input)?).map(json),
            (Kind::Command, ConfigRevert::NAME) => {
                self.config_revert(caller, &read(input)?).map(json)
            }
            (Kind::Command, ConfigRestore::NAME) => {
                self.config_restore(caller, &read(input)?).map(json)
            }
            (Kind::Command, ConfigHistoryDelete::NAME) => {
                self.config_history_delete(caller, &read(input)?).map(json)
            }
            (Kind::Command, Stop::NAME) => self.stop(caller, &read(input)?).map(json),
            (Kind::Command, SetVolume::NAME) => {
                self.set_output_volume(caller, &read(input)?).map(json)
            }
            (Kind::Command, Play::NAME) => self.play_item(caller, &read(input)?).map(json),
            (Kind::Command, Pause::NAME) => self.pause_playback(caller, &read(input)?).map(json),
            (Kind::Command, Resume::NAME) => self.resume_playback(caller, &read(input)?).map(json),
            (Kind::Command, Next::NAME) => self.next_entry(caller, &read(input)?).map(json),
            (Kind::Command, Previous::NAME) => self.previous_entry(caller, &read(input)?).map(json),
            (Kind::Command, rules::RunScene::NAME) => {
                self.run_scene(caller, &read(input)?).map(json)
            }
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
            (Kind::Command, RestartPlugin::NAME) => {
                self.restart_plugin(caller, &read(input)?).map(json)
            }
            (Kind::Command, ClearStateReplaced::NAME) => {
                read::<ClearStateReplaced>(input)?;
                self.clear_state_replaced(caller).map(json)
            }
            (Kind::Command, StartMode::NAME) => self.start_mode(caller, &read(input)?).map(json),
            (Kind::Command, StopMode::NAME) => self.stop_mode(caller, &read(input)?).map(json),
            (Kind::Command, BeginSignIn::NAME) => {
                self.begin_sign_in(caller, &read(input)?).map(json)
            }
            (Kind::Command, SignOut::NAME) => self.sign_out(caller, &read(input)?).map(json),
            (Kind::Command, history::Delete::NAME) => {
                self.history_delete(caller, &read(input)?).map(json)
            }
            (Kind::Command, FinishSignIn::NAME) => {
                self.finish_sign_in(caller, &read(input)?).map(json)
            }
            (Kind::Command, CompleteSignIn::NAME) => {
                self.complete_sign_in(caller, &read(input)?).map(json)
            }
            (Kind::Command, CreateScreen::NAME) => {
                self.screen_create(caller, &read(input)?).map(json)
            }
            (Kind::Command, UpdateScreen::NAME) => {
                self.screen_update(caller, &read(input)?).map(json)
            }
            (Kind::Command, RemoveScreen::NAME) => {
                self.screen_remove(caller, &read(input)?).map(json)
            }
            (Kind::Command, AddTile::NAME) => self.tile_add(caller, &read(input)?).map(json),
            (Kind::Command, UpdateTile::NAME) => self.tile_update(caller, &read(input)?).map(json),
            (Kind::Command, MoveTile::NAME) => self.tile_move(caller, &read(input)?).map(json),
            (Kind::Command, RemoveTile::NAME) => self.tile_remove(caller, &read(input)?).map(json),
            (Kind::Command, BindTile::NAME) => self.tile_bind(caller, &read(input)?).map(json),
            (Kind::Command, UnbindTile::NAME) => self.tile_unbind(caller, &read(input)?).map(json),
            (Kind::Command, HideTile::NAME) => self.tile_hide_for(caller, &read(input)?).map(json),
            (Kind::Command, ShowTile::NAME) => self.tile_show_for(caller, &read(input)?).map(json),
            (Kind::Command, SetBehaviour::NAME) => {
                self.behaviour_set(caller, &read(input)?).map(json)
            }
            (Kind::Command, ClearBehaviour::NAME) => {
                self.behaviour_clear(caller, &read(input)?).map(json)
            }
            (Kind::Command, profile::CreateProfile::NAME) => {
                self.profile_create(caller, &read(input)?).map(json)
            }
            (Kind::Command, profile::UpdateProfile::NAME) => {
                self.profile_update(caller, &read(input)?).map(json)
            }
            (Kind::Command, profile::RemoveProfile::NAME) => {
                self.profile_remove(caller, &read(input)?).map(json)
            }
            (Kind::Command, profile::AttachScreen::NAME) => {
                self.profile_attach_screen(caller, &read(input)?).map(json)
            }
            (Kind::Command, profile::DetachScreen::NAME) => {
                self.profile_detach_screen(caller, &read(input)?).map(json)
            }
            (Kind::Command, profile::SetHome::NAME) => {
                self.profile_set_home(caller, &read(input)?).map(json)
            }
            (Kind::Command, item::UpdateItem::NAME) => {
                self.item_update(caller, &read(input)?).map(json)
            }
            (Kind::Command, collection::CreateCollection::NAME) => {
                self.collection_create(caller, &read(input)?).map(json)
            }
            (Kind::Command, collection::AddToCollection::NAME) => {
                self.collection_add(caller, &read(input)?).map(json)
            }
            (Kind::Command, collection::RemoveFromCollection::NAME) => {
                self.collection_remove_item(caller, &read(input)?).map(json)
            }
            (Kind::Command, collection::MoveInCollection::NAME) => {
                self.collection_move_item(caller, &read(input)?).map(json)
            }
            (Kind::Command, collection::RemoveCollection::NAME) => {
                self.collection_remove(caller, &read(input)?).map(json)
            }
            (Kind::Command, rule::AddRule::NAME) => self.rule_add(caller, &read(input)?).map(json),
            (Kind::Command, rule::UpdateRule::NAME) => {
                self.rule_update(caller, &read(input)?).map(json)
            }
            (Kind::Command, rule::RemoveRule::NAME) => {
                self.rule_remove(caller, &read(input)?).map(json)
            }
            (Kind::Query, ListScreens::NAME) => self.screen_list(caller, &read(input)?).map(json),
            (Kind::Query, GetScreen::NAME) => self.screen_get(caller, &read(input)?).map(json),
            (Kind::Query, Screen::NAME) => self.screen(caller, &read(input)?).map(json),
            (Kind::Query, NowPlaying::NAME) => self.now_playing(caller, &read(input)?).map(json),
            (Kind::Query, Profile::NAME) => self.station_profile(caller, &read(input)?).map(json),
            (Kind::Query, Mode::NAME) => self.station_mode(caller, &read(input)?).map(json),
            (Kind::Query, Blocked::NAME) => self.station_blocked(caller, &read(input)?).map(json),
            (Kind::Query, Favourites::NAME) => self.favourites(caller, &read(input)?).map(json),
            (Kind::Query, Search::NAME) => self.search(caller, &read(input)?).map(json),
            (Kind::Query, ListTree::NAME) => self.list_tree(caller, &read(input)?).map(json),
            (Kind::Query, Entries::NAME) => self.series_entries(caller, &read(input)?).map(json),
            (Kind::Query, Users::NAME) => self.screen_users(caller, &read(input)?).map(json),
            (Kind::Query, ConfigGet::NAME) => self.config_get(caller, &read(input)?).map(json),
            (Kind::Query, Overrides::NAME) => {
                read::<Overrides>(input)?;
                self.overrides(caller).map(json)
            }
            (Kind::Query, ConfigHistory::NAME) => {
                self.config_history(caller, &read(input)?).map(json)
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
            (Kind::Query, Devices::NAME) => {
                read::<Devices>(input)?;
                self.devices(caller).map(json)
            }
            (Kind::Query, Overview::NAME) => {
                read::<Overview>(input)?;
                self.overview(caller).map(json)
            }
            (Kind::Query, audit::Log::NAME) => self.audit_log(caller, &read(input)?).map(json),
            (Kind::Query, history::List::NAME) => {
                self.history_list(caller, &read(input)?).map(json)
            }
            (Kind::Query, history::Status::NAME) => {
                self.history_status(caller, &read(input)?).map(json)
            }
            (Kind::Query, history::Listening::NAME) => {
                self.statistics_listening(caller, &read(input)?).map(json)
            }
            (Kind::Query, history::Top::NAME) => {
                self.statistics_top(caller, &read(input)?).map(json)
            }
            (Kind::Query, history::Blocked::NAME) => {
                self.statistics_blocked(caller, &read(input)?).map(json)
            }
            (Kind::Query, history::Limits::NAME) => {
                self.statistics_limits(caller, &read(input)?).map(json)
            }
            (Kind::Query, history::Unused::NAME) => {
                self.statistics_unused(caller, &read(input)?).map(json)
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
