//! Whether a caller may call an operation of the API (ADR 0013, ADR 0023, ADR 0036).
//!
//! Each operation names the permission it needs ([`jukelet_api::Permission`]); this module is the one place that
//! decides from it and from the caller's grants whether the caller may go on. The node's operations ask it first
//! thing, whoever carries the call to them, and the HTTP server asks it too before it reads a request's body, so that
//! a caller who may not call an operation learns nothing from what it sent. Where the permission depends on what the
//! call names, a profile, a user or the sections of the configuration an edit changes, the operation asks the
//! functions below once it has read the call.
//!
//! A caller who has not signed in is refused as not signed in (`authentication`, `not-signed-in`) for every operation
//! not open to anyone; any other caller who lacks a grant is refused as not permitted (`permission`), with the grant
//! it lacks as the reason. A caller that calls with a token is refused, too, what a person confirms first (ADR 0023):
//! the operations that say so ([`jukelet_api::ByToken::Confirmed`]) and an edit of the configuration outside what the
//! surfaces show and what their keys do (`permission`, `confirmation-needed`): rules, limits, modes and scenes can lift
//! a standing restriction, profiles carry their own (a volume, a PIN, whether they are private), and the rest is the
//! node's. The server keeps such a command and answers that it waits for a person (`crate::server`'s confirmations);
//! once a signed-in person approves it, it is made by a caller that says so ([`Caller::confirmed`]), which these checks
//! let through. What no token makes ([`jukelet_api::ByToken::Never`]) is refused to a token whoever confirms
//! (`person-needed`).

use crate::caller::{Access, Caller, ProfileScope};
use jukelet_api::config::Edit;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::{ByToken, Kind, Operation, Permission};
use jukelet_core::rules::Reach;
use jukelet_domain::id::ConfigKey;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// The kind and the permission of every operation of the API, by its name.
static OPERATIONS: LazyLock<BTreeMap<&'static str, (Kind, Permission)>> = LazyLock::new(|| {
    (jukelet_api::document::permissions().into_iter())
        .map(|(name, kind, permission)| (name, (kind, permission)))
        .collect()
});

/// The kind and the permission of the operation of this name, if the API has one.
pub fn of(name: &str) -> Option<(Kind, Permission)> {
    OPERATIONS.get(name).copied()
}

/// What a call made with a token may do with every operation of the API, by its name.
static BY_TOKEN: LazyLock<BTreeMap<&'static str, ByToken>> =
    LazyLock::new(|| jukelet_api::document::by_token().into_iter().collect());

/// What a call made with a token may do with the operation `name`. A name the API does not have says nothing, and is
/// not called with a token at all.
pub fn by_token(name: &str) -> ByToken {
    BY_TOKEN.get(name).copied().unwrap_or(ByToken::Never)
}

/// Whether `caller` may call the operation `O`, as far as the operation's permission says before the call is read.
/// `setup_needed` says whether the node has no user yet, where that is known; an operation of the setup is open to a
/// caller who has not signed in only while it has none.
pub fn check<O: Operation>(caller: &Caller, setup_needed: Option<bool>) -> Result<(), Error> {
    permit(caller, O::NAME, O::PERMISSION, setup_needed)
}

/// Whether `caller` may call the operation `name`, which needs `permission`, as far as that says before the call is
/// read. See [`check`].
pub fn permit(
    caller: &Caller,
    name: &str,
    permission: Permission,
    setup_needed: Option<bool>,
) -> Result<(), Error> {
    let grants = caller.grants();
    match permission {
        Permission::Anyone => return Ok(()),
        Permission::Setup if setup_needed == Some(true) => return Ok(()),
        _ if caller.is_anonymous() => return Err(not_signed_in(name)),
        _ => {}
    }
    let (granted, reason, what) = match permission {
        Permission::Anyone
        | Permission::Setup
        | Permission::SignedIn
        | Permission::ViewProfile
        | Permission::AdministerOrSelf => (true, "", ""),
        Permission::ControlPlayback | Permission::ControlProfile => (
            grants.control_playback,
            "control-needed",
            "the permission to control playback",
        ),
        Permission::EditScreens => (
            grants.edit_screens,
            "screen-editing-needed",
            "the permission to edit screens, series and cards",
        ),
        Permission::EditRules => (
            grants.edit_rules,
            "rule-editing-needed",
            "the permission to edit rules and to correct progress and counters",
        ),
        Permission::OverrideRestrictions => (
            grants.override_restrictions,
            "override-needed",
            "the permission to override standing restrictions",
        ),
        Permission::ViewEveryProfile => (
            grants.see_profiles == crate::caller::Access::Every,
            "history-needed",
            "the permission to view the history of every profile",
        ),
        Permission::EditConfiguration | Permission::EditAny => (
            grants.may_edit(),
            "editing-needed",
            "a permission to edit the configuration",
        ),
        Permission::Administer => (
            grants.administer,
            "administration-needed",
            "the permission to administer the node",
        ),
    };
    if !granted {
        return Err(not_permitted(reason, format!("'{name}' needs {what}")));
    }
    if caller.token().is_none() {
        return Ok(());
    }
    // A token asks for another token only with the scope `administration` (S-24): one of the other scopes is refused
    // at once, and does not wait for a person, so that a token cannot have a person grant it what it lacks.
    if name == <jukelet_api::token::MakeToken as Operation>::NAME
        && (caller.token_limit()).is_some_and(|limit| !limit.administer)
    {
        return Err(not_permitted(
            "administration-needed",
            format!("'{name}' is asked with a token only with the scope `administration`"),
        ));
    }
    match by_token(name) {
        ByToken::Allowed => Ok(()),
        ByToken::Confirmed if caller.confirmed() => Ok(()),
        ByToken::Confirmed => Err(confirmation_needed(&format!("'{name}'"))),
        ByToken::Never => Err(not_permitted(
            "person-needed",
            format!("'{name}' is never made with a token: its user makes it, signed in"),
        )),
    }
}

/// The operations of the API that `caller` may call, by name, in the order of their names: each that [`permit`]
/// lets it call, so as far as the operation's permission says before the call is read, and of those that name a
/// profile, only where the caller may view or act as some profile at all. [`permit`] lets such an operation through
/// before it reads which profile the call names; a caller that may view no profile, as a token without `read`, is
/// then refused it for every profile, so it is not among them. A command that a person confirms first is among them
/// for a token that may call it otherwise, as its call waits for a person rather than being refused (ADR 0023,
/// F-MCP-7); a query is not, as no query waits. `session.status` answers them, so that a program that calls with a
/// token, as an assistant's bridge, offers only what the token may call.
pub fn callable(caller: &Caller, setup_needed: Option<bool>) -> Vec<&'static str> {
    let grants = caller.grants();
    let views_some = grants.see_profiles != Access::none();
    let acts_as_some = views_some || grants.activate_private != Access::none();
    (OPERATIONS.iter())
        .filter(|(name, (kind, permission))| {
            match permit(caller, name, *permission, setup_needed) {
                Ok(()) => true,
                // A command that a person confirms first is called all the same: it waits for that person.
                Err(refused) => {
                    *kind == Kind::Command && refused.reason.as_deref() == Some(CONFIRMATION_NEEDED)
                }
            }
        })
        .filter(|(_, (_, permission))| match permission {
            Permission::ViewProfile => views_some,
            Permission::ControlProfile => acts_as_some,
            _ => true,
        })
        .map(|(name, _)| *name)
        .collect()
}

/// The refusal of what a person confirms first to a caller that calls with a token. The server keeps a command so
/// refused for a person to approve, and answers that it waits (`confirmation-pending`); a query so refused stays
/// refused, and is asked signed in.
pub fn confirmation_needed(what: &str) -> Error {
    not_permitted(
        CONFIRMATION_NEEDED,
        format!("{what} is made with a token only once a signed-in person confirms it"),
    )
}

/// The reason of [`confirmation_needed`].
pub const CONFIRMATION_NEEDED: &str = "confirmation-needed";

/// Whether `caller` may view the history and statistics of `profile`, as an operation of the permission
/// [`Permission::ViewProfile`] asks once it has read which profile the call names.
///
/// An operation answers a profile its caller may not view, or act as ([`may_act_as`]), exactly as it answers a key that
/// is no profile, so that no caller learns from it that a key it may not see is a profile (threat model 4.8).
pub fn may_view(caller: &Caller, profile: &ConfigKey) -> bool {
    caller.grants().see_profiles.allows(profile)
}

/// Whether `caller` may act as `profile`: view its history or activate it, as an operation of the permission
/// [`Permission::ControlProfile`] asks once it has read which profile the call names, and `history.delete` of the
/// permission [`Permission::EditRules`]: one of its own private profiles counts. See [`may_view`] for how a refusal is
/// answered.
pub fn may_act_as(caller: &Caller, profile: &ConfigKey) -> bool {
    caller.grants().may_act_as(profile)
}

/// Whether `caller` may play, through a station, into the history of the profile `profile`: any caller without a
/// token, and a caller with one only as a profile it may act as (ADR 0023: a token never acts for more than it may). A
/// press plays into the history of the profile active on its station, and a switch makes a profile the one presses play
/// into.
pub fn may_play_as(caller: &Caller, profile: &ConfigKey) -> bool {
    caller.token().is_none() || may_act_as(caller, profile)
}

/// The refusal of a press with a token on the station `station`, whose active profile the token may not act as, and of a
/// scene run there as a key's: it does not name the profile, which may be one the token may not know of.
pub fn token_cannot_press(station: &ConfigKey) -> Error {
    not_permitted(
        "token-cannot-act",
        format!(
            "the token may not act as the profile active on the station '{station}', into whose history a press or a \
             scene plays"
        ),
    )
}

/// Whether `caller` may have a station do what a press or a scene would reach, asked before any of it runs, by a press
/// and by a scene alike ([`Reach`]): any caller without a token. A token is refused a start or a stop of a mode
/// (`confirmation-needed`), as `station.start-mode` and `station.stop-mode`, and a switch to a profile it may not act as
/// or a rule's `play` for one (`token-cannot-act`, [`may_play_as`]), as `profile.switch`: by name, or as the
/// household's profile where the household has one of its own, `household`, which keeps a history and where to go on
/// as any profile does. The profile the node makes for a household without one keeps neither, and a play for it is not
/// held. The refusal does not name the profile, which may be one the token may not know of.
pub fn may_reach(
    caller: &Caller,
    reach: &Reach,
    household: Option<&ConfigKey>,
) -> Result<(), Error> {
    if caller.token().is_none() {
        return Ok(());
    }
    if reach.modes && !caller.confirmed() {
        return Err(confirmation_needed("a start or a stop of a mode"));
    }
    let household = household.filter(|_| reach.household);
    match (reach.profiles.iter())
        .chain(household)
        .all(|profile| may_play_as(caller, profile))
    {
        true => Ok(()),
        false => Err(not_permitted(
            "token-cannot-act",
            "the token may not act as a profile this would make active on the station or play for"
                .into(),
        )),
    }
}

/// Whether `caller` may have a scene send the household's HTTP requests `requests`, asked before any of it runs: any
/// caller without a token, and a token only those that a key sends, by itself, by a step of its list or of a scene, or
/// by a rule a press on it sets off (`on_keys`, [`Config::requests_on_keys`](jukelet_core::config::Config)). A person
/// writes the requests and puts on a key those a press may send: a token does not send one meant for a rule alone, as
/// one that turns the heating down at night, by running the scene of that rule (`confirmation-needed`).
pub fn may_send(
    caller: &Caller,
    requests: &[ConfigKey],
    on_keys: impl FnOnce() -> BTreeSet<ConfigKey>,
) -> Result<(), Error> {
    if caller.token().is_none() || caller.confirmed() || requests.is_empty() {
        return Ok(());
    }
    let on_keys = on_keys();
    match (requests.iter()).find(|request| !on_keys.contains(*request)) {
        Some(request) => Err(confirmation_needed(&format!(
            "a scene that sends the request '{request}', which no key sends,"
        ))),
        None => Ok(()),
    }
}

/// The refusal of a token's change of the configuration after which a key would send the household's HTTP request
/// `request`, which no key sent before: a person writes the requests, and puts on a key those a press may send.
pub fn token_cannot_give_a_key(request: &ConfigKey) -> Error {
    confirmation_needed(&format!(
        "a change after which a key sends the request '{request}', which no key sent before,"
    ))
}

/// The refusal of a switch with a token to the profile `profile`, which the token may not act as.
pub fn token_cannot_switch(profile: &ConfigKey) -> Error {
    not_permitted(
        "token-cannot-act",
        format!("the token may not act as the profile '{profile}', so it does not make it active"),
    )
}

/// The refusal of a call that names no profile and would show its station's active one, which the caller may not view:
/// it does not name the profile.
pub fn active_profile_not_viewable(station: &ConfigKey) -> Error {
    not_permitted(
        "history-needed",
        format!(
            "the caller may not view the history of the profile active on the station '{station}'"
        ),
    )
}

/// Whether an edit of a profile makes it private: one that sets its `visibility` to `private`, or the whole profile
/// to a map that does.
fn makes_private(edit: &Edit) -> bool {
    let Edit::Set { path, value } = edit else {
        return false;
    };
    let private = |value: &serde_json::Value| value.as_str() == Some("private");
    match path.as_slice() {
        [_, _] => value.get("visibility").is_some_and(private),
        [_, _, visibility] => visibility == "visibility" && private(value),
        _ => false,
    }
}

/// Whether `caller` may change the user `name`: administer the node, or be that user, as an operation of the
/// permission [`Permission::AdministerOrSelf`] asks once it has read which user the call names.
pub fn may_change_user(caller: &Caller, name: &str) -> Result<(), Error> {
    match caller.grants().administer || caller.user_name() == Some(name) {
        true => Ok(()),
        false => Err(not_permitted(
            "administration-needed",
            "only a caller that may administer the node changes another user".into(),
        )),
    }
}

/// What an edit of a section of the configuration needs (the first key of its path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    /// What the surfaces show and what their keys do.
    Screens,
    /// What applies to a listener, and when.
    Rules,
    /// The profiles, or one of them.
    Profiles,
    /// The rest: the household, its sources, outputs, stations, plugins, requests and voices.
    Node,
}

fn section(first: Option<&str>) -> Section {
    match first {
        Some(
            "screens" | "templates" | "series" | "collections" | "trees" | "items" | "behaviours"
            | "cards",
        ) => Section::Screens,
        Some("rules" | "rule-templates" | "modes" | "scenes") => Section::Rules,
        Some("profiles") => Section::Profiles,
        _ => Section::Node,
    }
}

/// Whether `caller` may make every edit of a configuration change, each by the section it changes, as
/// [`Permission::EditConfiguration`] describes. `private` says whether a profile is private, which only a caller that
/// may manage every profile changes; so does an edit that makes a profile private, and one of the whole map of
/// profiles, which may change one. What a change of the screens does to the keys is asked where the node applies it: a
/// token's that has a key send a request no key sent is refused there ([`token_cannot_give_a_key`]).
pub fn may_edit(
    caller: &Caller,
    edits: &[Edit],
    private: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    may_edit_granted(caller, edits, private)?;
    edits_confirmed(caller, edits)
}

/// What of [`may_edit`] the caller's grants decide: whether it may make every edit at all, a person's confirmation
/// aside. A dry run is answered once this holds, as it changes nothing and so waits for no one.
pub fn may_edit_granted(
    caller: &Caller,
    edits: &[Edit],
    private: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    let grants = caller.grants();
    for edit in edits {
        let path = match edit {
            Edit::Set { path, .. } | Edit::Drop { path } => path,
        };
        let first = path.first().map(String::as_str);
        let (granted, reason, what) = match section(first) {
            Section::Screens => (
                grants.edit_screens,
                "screen-editing-needed",
                "the permission to edit screens, series and cards",
            ),
            Section::Rules => (
                grants.edit_rules,
                "rule-editing-needed",
                "the permission to edit rules and limits",
            ),
            Section::Profiles => {
                // An edit of one profile that is public, and that it leaves public.
                let public =
                    path.get(1).is_some_and(|profile| !private(profile)) && !makes_private(edit);
                let granted = match grants.manage_profiles {
                    ProfileScope::Every => true,
                    ProfileScope::Public => public,
                    ProfileScope::None => false,
                };
                (
                    granted,
                    "profile-management-needed",
                    match public {
                        true => "the permission to manage profiles",
                        false => "the permission to manage every profile, private ones too",
                    },
                )
            }
            Section::Node => (
                grants.administer,
                "administration-needed",
                "the permission to administer the node",
            ),
        };
        let at = || match first {
            Some(first) => format!("'{first}'"),
            None => "the whole configuration".into(),
        };
        if !granted {
            return Err(not_permitted(
                reason,
                format!("an edit of {} needs {what}", at()),
            ));
        }
    }
    Ok(())
}

/// What of [`may_edit`] waits for a person: a token edits what the surfaces show and what their keys do, and a person
/// confirms the rest first.
pub fn edits_confirmed(caller: &Caller, edits: &[Edit]) -> Result<(), Error> {
    if caller.token().is_none() || caller.confirmed() {
        return Ok(());
    }
    for edit in edits {
        let path = match edit {
            Edit::Set { path, .. } | Edit::Drop { path } => path,
        };
        let first = path.first().map(String::as_str);
        if section(first) != Section::Screens {
            let at = match first {
                Some(first) => format!("'{first}'"),
                None => "the whole configuration".into(),
            };
            return Err(confirmation_needed(&format!("an edit of {at}")));
        }
    }
    Ok(())
}

/// Whether `caller` may edit the value at `path` of the configuration, by the section it is in, as [`may_edit`] lets an
/// edit there that makes no profile private: what of the household's overrides `config.overrides` shows it.
pub fn may_edit_at(caller: &Caller, path: &[String], private: impl Fn(&str) -> bool) -> bool {
    let edit = Edit::Drop {
        path: path.to_vec(),
    };
    may_edit(caller, core::slice::from_ref(&edit), private).is_ok()
}

/// The refusal of a caller who has not signed in.
pub fn not_signed_in(name: &str) -> Error {
    Error {
        kind: ErrorKind::Authentication,
        message: format!("sign in first: '{name}' is not open to a caller who has not signed in"),
        reason: Some("not-signed-in".into()),
    }
}

fn not_permitted(reason: &str, message: String) -> Error {
    Error {
        kind: ErrorKind::Permission,
        message,
        reason: Some(reason.into()),
    }
}
