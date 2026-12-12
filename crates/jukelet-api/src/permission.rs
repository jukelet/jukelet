//! Who may call an operation (ADR 0013, ADR 0023, ADR 0036).
//!
//! Every operation names the permission it needs ([`crate::Operation::PERMISSION`]), so that an operation cannot be
//! added without one. The node checks it for each call, from the grants of the caller's role, and the published
//! documents show it for each operation. Where a permission depends on what the call names, as a profile, the node
//! checks that part when it reads the call.
//!
//! A caller who has not signed in is no user and has no role: it may call the operations open to [`Anyone`] and,
//! while the node has no user yet, those of the [`Setup`]; every other call is refused as not signed in. A program on
//! the node's own machine that asks without signing in may do everything, as whoever has the machine has the
//! configuration and the identity data too.
//!
//! A call made with a token ([`crate::token`]) has no more than its user's grants and its scopes give, and is refused
//! for the operations of [`PRIVILEGED`], which a person confirms first (ADR 0023).
//!
//! [`Anyone`]: Permission::Anyone
//! [`Setup`]: Permission::Setup

use crate::Operation;
use crate::account::{BeginSignIn, CompleteSignIn, FinishSignIn, SignOut};
use crate::config::{
    History as ConfigHistory, HistoryDelete as DeleteConfigHistory, Restore, Revert,
};
use crate::history::Delete as DeleteHistory;
use crate::node::{ClearStateReplaced, RestartPlugin};
use crate::rules::Reset;
use crate::station::{StartMode, StopMode};
use crate::token::{MakeToken, RevokeToken};
use crate::user::{CreateUser, RemoveUser, SetPassword, SetRole};

/// The operations a call made with a token may not make until a person confirms it (ADR 0023, F-MCP-7): those that
/// make or change users and tokens, set the secrets of a source's account, reset a limit's count, delete a profile's
/// history, which cannot be undone, start or end a mode, which changes the rules that bind a station, make a plugin's
/// instance anew, and clear a replaced state database; and those that read the history of the configuration, which
/// holds what a person wrote in every section, take back a step of it whoever made it, bring the documents back to
/// before a step, or delete that history. Until the node asks for confirmations, such a call is refused
/// (`confirmation-needed`); the user makes it signed in. An edit of the configuration that needs the permission to
/// administer the node, as of plugins, sources and secrets, is refused the same way.
pub const PRIVILEGED: [&str; 20] = [
    CreateUser::NAME,
    RemoveUser::NAME,
    SetRole::NAME,
    SetPassword::NAME,
    MakeToken::NAME,
    RevokeToken::NAME,
    BeginSignIn::NAME,
    FinishSignIn::NAME,
    CompleteSignIn::NAME,
    SignOut::NAME,
    StartMode::NAME,
    StopMode::NAME,
    Reset::NAME,
    DeleteHistory::NAME,
    RestartPlugin::NAME,
    ClearStateReplaced::NAME,
    ConfigHistory::NAME,
    Revert::NAME,
    Restore::NAME,
    DeleteConfigHistory::NAME,
];

/// What a caller needs to call an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Permission {
    /// Nothing: anyone who reaches the API, also before signing in.
    Anyone,
    /// Nothing while the node has no user yet; once it has one, a signed-in caller.
    Setup,
    /// A signed-in caller of any role, a guest too: what the node plays and shows, as anyone in the room sees it.
    SignedIn,
    /// The permission to control playback from the remote.
    ControlPlayback,
    /// The permission to control playback, for a profile the caller may act as: one whose history it may view, or a
    /// private profile it may activate.
    ControlProfile,
    /// The permission to edit screens, series and cards.
    EditScreens,
    /// The permission to edit rules and limits, and to correct progress and counters.
    EditRules,
    /// The permission to override standing restrictions.
    OverrideRestrictions,
    /// The permission to view the history and statistics of the profile the call names.
    ViewProfile,
    /// The permission to view the history and statistics of every profile: for a journal that mixes them.
    ViewEveryProfile,
    /// The permission for each section of the configuration an edit changes: screens, series, cards and what they
    /// show need [`EditScreens`](Self::EditScreens); rules, modes and scenes [`EditRules`](Self::EditRules);
    /// profiles the permission to manage them; everything else [`Administer`](Self::Administer).
    EditConfiguration,
    /// Any of the permissions to edit the configuration.
    EditAny,
    /// The permission to administer the node: its users, tokens, plugins, sources, secrets and updates.
    Administer,
    /// The permission to administer the node, or nothing for a call on the caller's own user.
    AdministerOrSelf,
}

impl Permission {
    /// A stable word for the permission, as the published documents name it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Anyone => "anyone",
            Self::Setup => "setup",
            Self::SignedIn => "signed-in",
            Self::ControlPlayback => "control-playback",
            Self::ControlProfile => "control-profile",
            Self::EditScreens => "edit-screens",
            Self::EditRules => "edit-rules",
            Self::OverrideRestrictions => "override-restrictions",
            Self::ViewProfile => "view-profile",
            Self::ViewEveryProfile => "view-every-profile",
            Self::EditConfiguration => "edit-configuration",
            Self::EditAny => "edit-any",
            Self::Administer => "administer",
            Self::AdministerOrSelf => "administer-or-self",
        }
    }

    /// Who may call an operation that needs the permission, in a sentence, for the published documents.
    pub fn described(self) -> &'static str {
        match self {
            Self::Anyone => "Anyone, also a caller who has not signed in.",
            Self::Setup => {
                "Anyone while the node has no user yet; once it has one, a signed-in caller."
            }
            Self::SignedIn => "A signed-in caller of any role, a guest too.",
            Self::ControlPlayback => {
                "A caller that may control playback: an administrator or a member."
            }
            Self::ControlProfile => {
                "A caller that may control playback, for a profile whose history it may view or a private profile it \
                 may activate."
            }
            Self::EditScreens => {
                "A caller that may edit screens, series and cards: an administrator or a member."
            }
            Self::EditRules => {
                "A caller that may edit rules and limits and correct progress and counters: an administrator or a \
                 member."
            }
            Self::OverrideRestrictions => {
                "A caller that may override standing restrictions: an administrator or a member."
            }
            Self::ViewProfile => {
                "A caller that may view the history of the profile named: an administrator, or a member permitted \
                 the profile."
            }
            Self::ViewEveryProfile => {
                "A caller that may view the history of every profile: an administrator."
            }
            Self::EditConfiguration => {
                "A caller with the permission each edit needs by the section it changes: screens, templates, series, \
                 collections, trees, items, behaviours and cards need the permission to edit screens; rules, rule \
                 templates, modes and scenes the permission to edit rules; profiles the permission to manage them, \
                 which a member has for the profiles that are no user's private ones; everything else the \
                 permission to administer the node."
            }
            Self::EditAny => "A caller that may edit any part of the configuration.",
            Self::Administer => "A caller that may administer the node: an administrator.",
            Self::AdministerOrSelf => {
                "A caller that may administer the node, or a user for itself."
            }
        }
    }
}
