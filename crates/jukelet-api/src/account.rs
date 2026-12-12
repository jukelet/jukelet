//! The accounts of sources (F-SRC-10): signing one in, and what the node has to say about them (S-19).
//!
//! A sign-in is the source's own: the node keeps none of what the service gives, and passes on what the source says.
//! It is begun for one account of one source, a person signs in at the service in a browser, and it is finished with
//! what the browser was sent back with. The node gives each sign-in a state, which the service sends back with its
//! answer: the address the person copies has it, and a page of the node's that the project's relay page sends the
//! browser back to hands it on with the answer (`account.sign-in.complete`).

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `account.sign-in.begin`: begins the sign-in of an account at its source's service, in place of one begun before
/// for it. What is brought back for it is taken for ten minutes. Refused with `validation` for a source or an
/// account the configuration does not have (`unknown-source`, `unknown-account`) and for an `origin` the node does
/// not send a browser back to (`origin-not-the-page`, `origin-not-local`), and with `unavailable` for a source that
/// has no sign-in (`not-supported`) or cannot begin one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct BeginSignIn {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// The account's key in the configuration.
    pub account: String,
    /// The origin of the node's page that begins the sign-in, as the browser writes it (`location.origin`), for the
    /// service's answer to come back to that page: the project's relay page sends the browser to
    /// `<origin>/accounts/finish`, which completes the sign-in with `account.sign-in.complete`. Taken only from that
    /// page itself, as the request's `Origin` says, and only on a local network: an address of loopback, of a private
    /// network or of a link, a name of one label, or a name under `local`, `lan`, `home`, `home.arpa`, `internal` or
    /// `localhost`, as the relay page takes. Without it, the relay page shows the address for the person to copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

impl Operation for BeginSignIn {
    const NAME: &'static str = "account.sign-in.begin";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = SignInBegun;
}

/// A sign-in that was begun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SignInBegun {
    /// The address a person opens in a browser to sign in at the service.
    pub open: String,
    /// What the person brings back from there for `account.sign-in.finish`.
    pub bring_back: BringBack,
}

/// What a person brings back from a service's pages to finish a sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BringBack {
    /// The address the browser was sent to in the end, copied whole from its address bar. The page there need not
    /// open: the address is what counts.
    RedirectedAddress,
}

/// `account.sign-in.finish`: finishes the sign-in begun for an account with what the person brought back.
///
/// What was brought back carries the sign-in's state, and the first answer taken with it counts, whether it came
/// here or to `account.sign-in.complete`. A source that asks its service answers `pending` first: the same command is
/// sent again, a moment later, until the answer is another. Refused with `validation` when what was brought back is
/// not what the sign-in waits for (`not-the-answer`, as a code without its state; the sign-in still waits) or the
/// source or the account is not there; with `conflict` when no sign-in was begun or the one begun is over
/// (`not-begun`), or when the sign-in took another answer first (`answered`); with `permission` when the service
/// refuses the sign-in or the account (`refused-by-service`; it is begun again); and with `unavailable` when the
/// service cannot be asked now (`unreachable`, `rate-limited`; the same answer, or another, is sent again later).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FinishSignIn {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    pub account: String,
    /// What the person brought back, as [`SignInBegun::bring_back`] says. It is a secret for a few minutes: the
    /// node keeps it out of its log.
    pub answer: String,
}

/// What was brought back is not shown: a command that is printed, as in a log or a failed assertion, does not give
/// it away.
impl core::fmt::Debug for FinishSignIn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FinishSignIn")
            .field("source", &self.source)
            .field("account", &self.account)
            .finish_non_exhaustive()
    }
}

impl Operation for FinishSignIn {
    const NAME: &'static str = "account.sign-in.finish";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = SignInFinished;
}

/// `account.sign-in.complete`: completes a sign-in with the service's answer as the node's page `/accounts/finish`
/// was opened with it, by the project's relay page: the state the node gave the sign-in, with the code or the
/// service's refusal. The node finds the sign-in by its state, so the page need not know which account it is for.
///
/// Answered and refused as `account.sign-in.finish` is, and the source and the account are named in the answer. A
/// state of no sign-in that waits, or of one begun more than ten minutes before (twenty while its source asks its
/// service about an answer), is refused with `conflict` (`not-begun`); a state that has been answered with another
/// code is refused with `conflict` (`answered`), so that
/// the first answer is the one that counts; the service's refusal, as when the person did not agree, with
/// `permission` (`refused-by-service`). Refused with `validation` (`malformed`) unless it has exactly one of `code`
/// and `error`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CompleteSignIn {
    /// The state the service sent back.
    pub state: String,
    /// The code the service sent back, when the person agreed. It is a secret for a few minutes: the node keeps it out
    /// of its log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The service's word for why it did not sign the account in, as `access_denied`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Neither the state nor the code is shown: a command that is printed does not give them away.
impl core::fmt::Debug for CompleteSignIn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CompleteSignIn")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl Operation for CompleteSignIn {
    const NAME: &'static str = "account.sign-in.complete";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = SignInCompleted;
}

/// What became of a sign-in that was to be completed, and whose it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SignInCompleted {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// The account's key in the configuration.
    pub account: String,
    pub state: SignInState,
    /// What the service calls who signed in, as in [`SignInFinished`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

/// What became of a sign-in that was to be finished.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SignInFinished {
    pub state: SignInState,
    /// What the service calls who signed in, if it said and the account is signed in, so that a person sees whether
    /// it is the account they meant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SignInState {
    /// The source is asking its service: the same command is sent again.
    Pending,
    /// The account is signed in.
    SignedIn,
}

/// `account.sign-out`: signs an account out on the node. Its source forgets what it keeps of the sign-in, a sign-in
/// under way for the account is over, and its tiles say "authorisation needed" until someone signs in again. An
/// account that is not signed in is no failure. It also takes a source and an account that the configuration no
/// longer names, when the node still keeps a sign-in under them (`sign-in-kept-unused` of `account.notices`): what
/// is kept is then removed. The service is not asked: what the person agreed to there stays until they take it back
/// there. Refused as `account.sign-in.begin` is; `unavailable` with `not-forgotten` says that the account is signed
/// out and that what was kept of it could not be taken away yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SignOut {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// The account's key in the configuration.
    pub account: String,
}

impl Operation for SignOut {
    const NAME: &'static str = "account.sign-out";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `account.notices`: what the node has to say about the accounts of its sources, for a person to act on.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Notices {}

impl Operation for Notices {
    const NAME: &'static str = "account.notices";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Noticed;
}

/// The notices about accounts, in the order of their sources and accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Noticed {
    pub notices: Vec<Notice>,
}

/// One thing to know about an account of a source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Notice {
    pub kind: NoticeKind,
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// The account's key in the configuration.
    pub account: String,
    /// What people call the account: the configuration's label, or its key.
    pub label: String,
    /// For `sign-in-ends-soon`, in how many whole days the sign-in runs out; 0 when the day has come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    /// The notice in English, with what to do about it. Clients show their own text for the kind.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum NoticeKind {
    /// The account is not signed in: its tiles say "authorisation needed" and play nothing until someone signs in
    /// (S-19).
    AuthorisationNeeded,
    /// The account's sign-in runs out soon, as far as its source knows: signing in again before then keeps its
    /// tiles playing.
    SignInEndsSoon,
    /// The source could not keep the account's sign-in: it holds while the node runs and ends when it stops.
    SignInNotKept,
    /// The account's sign-in runs out, and its source cannot say when: no `sign-in-ends-soon` will come before it
    /// does. The message says why and what gives the day.
    SignInEndUnknown,
    /// The node keeps a sign-in under this source and account that nothing uses: the configuration no longer
    /// names the account or the source, or the source runs with another app at the service than the one the
    /// sign-in was made with. It is not removed by itself; `account.sign-out` with the same source and account
    /// removes it. The notice names the keys only, nothing of what is kept.
    SignInKeptUnused,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn what_was_brought_back_from_a_sign_in_is_not_printed() {
        let finish = FinishSignIn {
            source: "music".parse().unwrap(),
            account: "kids".into(),
            answer: "http://127.0.0.1:8721/jukelet?code=made-up-code&state=made-up-state".into(),
        };
        let printed = format!("{finish:?}");
        assert!(
            printed.contains("kids") && printed.contains("music"),
            "{printed}"
        );
        assert!(!printed.contains("made-up"), "{printed}");
        let complete = CompleteSignIn {
            state: "made-up-state".into(),
            code: Some("made-up-code".into()),
            error: None,
        };
        let printed = format!("{complete:?}");
        assert!(!printed.contains("made-up"), "{printed}");
    }
}
