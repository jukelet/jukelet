//! Calls made with a token that wait for a person (ADR 0023, F-MCP-7, S-24).
//!
//! A command that a person confirms first is not made when a token calls it: the server keeps the call here, exactly
//! as the token sent it, with the token that sent it, and answers `confirmation-pending` with an identifier as the
//! reason ([`hold`]). A signed-in person who may make the command approves it ([`approve`]), and the server then makes
//! the call as the token's user within the token, as it is at that moment, narrowed to what the person may do too
//! ([`Caller::confirmed_by`]), through the route the token's call took; or the person denies it ([`deny`]). The token
//! learns what came of it from `confirmation.list` ([`list`]).
//!
//! What confirms is a signed-in person in a session: never a token, whatever its scopes, so that no assistant confirms
//! its own call, and never a program of the node's machine that did not sign in, which may be the assistant itself. A
//! PIN the caller types itself confirms nothing (ADR 0023), so none is asked for.
//!
//! The calls are kept in memory only: a restart forgets them, and a token asks again. The table is bounded: a call
//! waits [`PENDING_MINUTES`] at most, what came of one is kept [`KEPT_MINUTES`], a token has at most
//! [`PENDING_MOST_A_TOKEN`] waiting, all tokens of a user [`PENDING_MOST_A_USER`], and all tokens together
//! [`KEPT_MOST`] kept, and a body is at most [`BODY_MOST`]
//! bytes. Each step is in the audit trail: asked, approved, denied, expired; what the call then did is traced as the
//! command traces it, with the token as who did it.

use super::access::Asked;
use super::{Api, Ask, Call, respond};
use crate::caller::Caller;
use crate::users::Hashed;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use jukelet_api::Operation;
use jukelet_api::audit::Audited;
use jukelet_api::confirmation::{
    BODY_MOST, Confirmation, Confirmations as Listed, KEPT_MINUTES, KEPT_MOST, List,
    PENDING_MINUTES, PENDING_MOST_A_TOKEN, PENDING_MOST_A_USER, State,
};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::history::{Delete, Deleted};

use serde_json::Value;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

/// How long a call waits for a person.
const PENDING: Duration = Duration::from_secs(PENDING_MINUTES as u64 * 60);

/// How long what came of a call is kept once it was answered or ended.
const KEPT: Duration = Duration::from_secs(KEPT_MINUTES as u64 * 60);

/// The calls that wait for a person, and what came of those answered lately.
#[derive(Debug, Default)]
pub(super) struct Confirmations {
    kept: Mutex<Vec<Kept>>,
}

/// A call kept for a person.
#[derive(Debug, Clone)]
struct Kept {
    id: String,
    operation: String,
    arguments: Value,
    /// The token's user and the token's name, as the token's caller names them.
    user: String,
    token: String,
    /// The hash of the token's secret, by which its caller is made anew when a person approves the call.
    hashed: Hashed,
    /// When it was asked, by the server's clock and in seconds since 1970.
    asked: Instant,
    asked_unix: u64,
    state: State,
    decided_by: Option<String>,
    decided: Option<(Instant, u64)>,
    result: Option<Value>,
    error: Option<Error>,
    /// Whether an assistant called it over MCP: then it is held to the assistant's guards again when it is approved.
    assistant: bool,
    /// What the call would have done when it was kept, where that hangs on what can change ([`crate::node::Node::target`]):
    /// it is made only while it would do the same.
    target: Option<String>,
    /// For `token.make`: when the token it makes would end, in seconds since 1970, as the node worked it out when the
    /// call was kept ([`crate::node::Node::token_ends`]).
    token_ends: Option<u64>,
    /// Whether the token that asked was told what came of it, once it was over.
    fetched: bool,
}

impl Kept {
    /// What `caller`, which carries the token of the hash `bearer` if it carries one, is told of it: the answer of the
    /// call only if the caller is the token that asked.
    fn told(&self, caller: &Caller, bearer: Option<&Hashed>) -> Confirmation {
        let utc = |unix: u64| crate::node::utc(unix.saturating_mul(1000));
        Confirmation {
            id: self.id.clone(),
            operation: self.operation.clone(),
            arguments: self.arguments.clone(),
            user: self.user.clone(),
            token: self.token.clone(),
            asked: utc(self.asked_unix),
            expires: utc(self.asked_unix + PENDING.as_secs()),
            token_ends: self.token_ends.map(utc),
            state: self.state,
            decided_by: self.decided_by.clone(),
            decided: self.decided.map(|(_, unix)| utc(unix)),
            result: (self.result.clone()).filter(|_| self.asked_by(caller, bearer)),
            error: self.error.clone(),
        }
    }

    /// Whether `caller`, which carries the token of the hash `bearer`, is the token that asked for it: the same secret,
    /// not only the same name, so that a token made later under the name of a revoked one is not given what the
    /// revoked one asked for.
    fn asked_by(&self, caller: &Caller, bearer: Option<&Hashed>) -> bool {
        caller.token().is_some() && bearer == Some(&self.hashed)
    }

    /// Whether `caller` may see it: the token that asked, by its secret; the token's user, signed in; or one that may
    /// administer the node. Another token of the same user, also one of the same name, does not see it.
    fn seen_by(&self, caller: &Caller, bearer: Option<&Hashed>) -> bool {
        match caller.token() {
            Some(_) => self.asked_by(caller, bearer),
            None => caller.grants().administer || caller.user_name() == Some(self.user.as_str()),
        }
    }

    /// Whether it is answered or ended, and when.
    fn decided_at(&self) -> Option<Instant> {
        self.decided.map(|(at, _)| at)
    }
}

impl Confirmations {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether a refusal of a call made with a token is one that waits for a person.
pub(super) fn waits(refused: &Error) -> bool {
    refused.kind == ErrorKind::Permission
        && refused.reason.as_deref() == Some(crate::permissions::CONFIRMATION_NEEDED)
}

/// The refusal of a call that would wait for a person, but whose body is too long to keep.
pub(super) fn too_large() -> Response {
    respond(&Error {
        kind: ErrorKind::Validation,
        message: format!(
            "a call that waits for a person is kept up to {BODY_MOST} bytes, and this one is longer: make it signed in"
        ),
        reason: Some("too-large-to-keep".into()),
    })
}

/// Whether a call is over: what came of it is known, so it may give way to a new call. A call that waits is not, nor one
/// that was approved and is being made, whose answer is still to be kept.
fn over(state: State) -> bool {
    matches!(
        state,
        State::Done | State::Failed | State::Denied | State::Expired
    )
}

/// Whether what came of a call may give way to another call before it is forgotten: it is over, and it was not made, or
/// the token that asked was told what came of it. What a call answered, as a new token's secret, or why it failed, is
/// the asking token's alone, and the calls of others do not take it away before the token learned it.
fn may_give_way(call: &Kept) -> bool {
    over(call.state) && (call.fetched || !matches!(call.state, State::Done | State::Failed))
}

/// Makes room for one more call in `kept`: what came of calls that may give way does, the oldest first; calls that
/// wait or are being made, and what came of a call its token has not learned yet, do not. Answers whether there is
/// room.
fn make_room(kept: &mut Vec<Kept>) -> bool {
    while kept.len() >= KEPT_MOST {
        match kept.iter().position(may_give_way) {
            Some(oldest) => drop(kept.remove(oldest)),
            None => return false,
        }
    }
    true
}

/// Ends what waited too long, and forgets what came of a call kept long enough, as `now` says; answers what ended, for
/// the audit trail.
fn tidy(kept: &mut Vec<Kept>, now: Instant) -> Vec<(String, String)> {
    let mut ended = Vec::new();
    for call in kept.iter_mut() {
        if call.state == State::Pending && now.saturating_duration_since(call.asked) >= PENDING {
            // It ended when its time was up, whenever that is seen.
            call.state = State::Expired;
            call.decided = Some((call.asked + PENDING, call.asked_unix + PENDING.as_secs()));
            ended.push((call.id.clone(), call.operation.clone()));
        }
    }
    // A call being made is kept until what came of it is known, however long that takes.
    kept.retain(|call| {
        !over(call.state)
            || (call.decided_at())
                .is_none_or(|decided| now.saturating_duration_since(decided) < KEPT)
    });
    ended
}

/// [`tidy`] on the server's table, with an entry in the audit trail of each call that ended unanswered.
fn tidied(api: &Api) {
    let ended = {
        let mut kept = api.confirmations.lock();
        tidy(&mut kept, api.access.clock.instant())
    };
    for (id, operation) in ended {
        let (answer, _) = oneshot::channel();
        let what = Audited::ConfirmationExpired { id, operation };
        let _ = api.node.send(Ask::Audit(None, what, answer));
    }
}

/// How often what waits is looked at for what expired, so that its entry in the audit trail is written soon after its
/// time is up, also while nobody asks.
const SWEEP: Duration = Duration::from_secs(5);

/// Ends what waited too long every [`SWEEP`], with its entry in the audit trail, as long as the server runs.
pub(super) async fn sweep(api: Api) {
    let mut every = tokio::time::interval(SWEEP);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        tidied(&api);
    }
}

/// Ends every call that waits as the server stops, which forgets them, with an entry in the audit trail of each as
/// expired: so that the trail does not keep a call asked for without an end where the node stopped as it should. A
/// node that did not stop so, as one whose power was cut, leaves the call asked for without an end.
pub(super) fn stopping(api: &Api) {
    let ended: Vec<(String, String)> = {
        let mut kept = api.confirmations.lock();
        let (now, unix) = (api.access.clock.instant(), api.access.clock.unix());
        (kept.iter_mut())
            .filter(|call| call.state == State::Pending)
            .map(|call| {
                call.state = State::Expired;
                call.decided = Some((now, unix));
                (call.id.clone(), call.operation.clone())
            })
            .collect()
    };
    for (id, operation) in ended {
        let (answer, _) = oneshot::channel();
        let what = Audited::ConfirmationExpired { id, operation };
        let _ = api.node.send(Ask::Audit(None, what, answer));
    }
}

/// Writes `what` to the audit trail as `caller`'s; answers whether the trail took it.
async fn audited(api: &Api, caller: &Caller, what: Audited) -> bool {
    let written = super::ask(api, |answer| {
        Ask::Audit(Some(Box::new(caller.clone())), what, answer)
    })
    .await;
    written.unwrap_or(false)
}

fn not_traced() -> Response {
    respond(&Error {
        kind: ErrorKind::Unavailable,
        message: "the audit trail did not take it, so it was not done".into(),
        reason: Some("not-traced".into()),
    })
}

/// A new identifier: 64 random bits in hexadecimal, so that one does not name a call of before a restart.
fn identifier() -> Option<String> {
    let mut bytes = [0_u8; 8];
    crate::identity::random(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Keeps the command `name`, which `caller` called with a token and a person confirms first, with its `body`, and
/// answers that it waits (`confirmation-pending`). Refused, and not kept, where the body is no JSON, the token has as
/// many calls waiting as it may, the table is full of calls that wait, or the trail does not take it.
pub(super) async fn hold(
    api: &Api,
    caller: &Caller,
    asked: &Asked,
    name: &str,
    body: &[u8],
) -> Response {
    let (Some(token), Some(user), Some(secret)) =
        (caller.token(), caller.user_name(), asked.bearer.as_deref())
    else {
        return respond(&crate::permissions::confirmation_needed(&format!(
            "'{name}'"
        )));
    };
    let arguments: Value = match serde_json::from_slice(body) {
        Ok(arguments) => arguments,
        Err(error) => {
            return super::failure(ErrorKind::Validation, "malformed", &error.to_string());
        }
    };
    // A call the command could not read is answered so now, as when it is made, and not kept for a person to approve
    // what would only fail then.
    if let Some(Err(error)) = readable(name, &arguments) {
        return super::failure(ErrorKind::Validation, "malformed", &error.to_string());
    }
    if let Some(refused) = carries_access(name, &arguments) {
        return respond(&refused);
    }
    let Some(id) = identifier() else {
        return super::failure(
            ErrorKind::Unavailable,
            "no-random",
            "the system gave no random bytes for the confirmation's identifier",
        );
    };
    tidied(api);
    let hashed = Hashed::of(secret);
    let room = |kept: &mut Vec<Kept>| -> Result<(), Error> {
        let waiting = |call: &&Kept| call.state == State::Pending;
        let of_token = (kept.iter().filter(waiting))
            .filter(|call| call.hashed == hashed)
            .count();
        if of_token >= PENDING_MOST_A_TOKEN {
            return Err(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "the token has {PENDING_MOST_A_TOKEN} calls that wait for a person already: a person answers them \
                     first"
                ),
                reason: Some("too-many-pending".into()),
            });
        }
        let of_user = (kept.iter().filter(waiting))
            .filter(|call| call.user == user)
            .count();
        if of_user >= PENDING_MOST_A_USER {
            return Err(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "the tokens of '{user}' have {PENDING_MOST_A_USER} calls that wait for a person already: a person \
                     answers them first"
                ),
                reason: Some("too-many-pending".into()),
            });
        }
        match make_room(kept) {
            true => Ok(()),
            false => Err(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "{KEPT_MOST} calls wait for a person, are being made, or hold what the token that asked has not \
                     learned yet, already: a person answers them first, or the tokens learn what came of theirs"
                ),
                reason: Some("too-many-pending".into()),
            }),
        }
    };
    if let Err(full) = room(&mut api.confirmations.lock()) {
        return respond(&full);
    }
    // What the call would do, where that hangs on what can change while it waits, is kept with it: the person
    // confirms what it does now, not what it would do later.
    let target = super::answer(api, caller.clone(), |reply| {
        Call::Target(name.to_owned(), arguments.clone(), reply)
    })
    .await
    .ok()
    .flatten();
    // When a token it makes would end, which the person is shown: a token's token may end with the token.
    let token_ends =
        match serde_json::from_value::<jukelet_api::token::MakeToken>(arguments.clone()) {
            Ok(make) if name == jukelet_api::token::MakeToken::NAME => {
                super::answer(api, caller.clone(), |reply| Call::TokenEnds(make, reply))
                    .await
                    .ok()
                    .flatten()
            }
            _ => None,
        };
    // Written before the call is kept: a call the trail cannot have waits for no one.
    let what = Audited::ConfirmationAsked {
        id: id.clone(),
        operation: name.to_owned(),
    };
    if !audited(api, caller, what).await {
        return not_traced();
    }
    let call = Kept {
        id: id.clone(),
        operation: name.to_owned(),
        arguments,
        user: user.to_owned(),
        token: token.to_owned(),
        hashed: hashed.clone(),
        asked: api.access.clock.instant(),
        asked_unix: api.access.clock.unix(),
        state: State::Pending,
        decided_by: None,
        decided: None,
        result: None,
        error: None,
        assistant: asked.assistant,
        target,
        token_ends,
        fetched: false,
    };
    {
        let mut kept = api.confirmations.lock();
        if let Err(full) = room(&mut kept) {
            return respond(&full);
        }
        kept.push(call);
    }
    respond(&Error {
        kind: ErrorKind::ConfirmationPending,
        message: format!(
            "'{name}' was not made: it waits for a person to confirm it in the WebUI, signed in, within \
             {PENDING_MINUTES} minutes; nothing is done until then. `confirmation.list` with the identifier '{id}' \
             says what became of it"
        ),
        reason: Some(id),
    })
}

/// Whether the command `name` reads `arguments` as its body, as it does when it is made; none for a command that is
/// never kept for a person.
fn readable(name: &str, arguments: &Value) -> Option<Result<(), serde_json::Error>> {
    fn read<T: serde::de::DeserializeOwned>(arguments: &Value) -> Result<(), serde_json::Error> {
        T::deserialize(arguments).map(drop)
    }
    use jukelet_api::{
        account, behaviour, config, node, rules, screen, station, surface, tile, token, user,
    };
    Some(match name {
        station::StartMode::NAME => read::<station::StartMode>(arguments),
        station::StopMode::NAME => read::<station::StopMode>(arguments),
        rules::Reset::NAME => read::<rules::Reset>(arguments),
        token::MakeToken::NAME => read::<token::MakeToken>(arguments),
        token::RevokeToken::NAME => read::<token::RevokeToken>(arguments),
        user::RemoveUser::NAME => read::<user::RemoveUser>(arguments),
        user::SetRole::NAME => read::<user::SetRole>(arguments),
        account::SignOut::NAME => read::<account::SignOut>(arguments),
        node::RestartPlugin::NAME => read::<node::RestartPlugin>(arguments),
        node::ClearStateReplaced::NAME => read::<node::ClearStateReplaced>(arguments),
        Delete::NAME => read::<Delete>(arguments),
        config::Change::NAME => read::<config::Change>(arguments),
        config::Undo::NAME => read::<config::Undo>(arguments),
        config::Revert::NAME => read::<config::Revert>(arguments),
        config::Restore::NAME => read::<config::Restore>(arguments),
        config::HistoryDelete::NAME => read::<config::HistoryDelete>(arguments),
        surface::Press::NAME => read::<surface::Press>(arguments),
        rules::RunScene::NAME => read::<rules::RunScene>(arguments),
        // The commands that change the configuration one thing at a time: a removal waits by its name, and each of
        // them where what it changes does ([`crate::node::Node::target`]).
        screen::CreateScreen::NAME => read::<screen::CreateScreen>(arguments),
        screen::UpdateScreen::NAME => read::<screen::UpdateScreen>(arguments),
        screen::RemoveScreen::NAME => read::<screen::RemoveScreen>(arguments),
        tile::AddTile::NAME => read::<tile::AddTile>(arguments),
        tile::UpdateTile::NAME => read::<tile::UpdateTile>(arguments),
        tile::MoveTile::NAME => read::<tile::MoveTile>(arguments),
        tile::RemoveTile::NAME => read::<tile::RemoveTile>(arguments),
        tile::BindTile::NAME => read::<tile::BindTile>(arguments),
        tile::UnbindTile::NAME => read::<tile::UnbindTile>(arguments),
        tile::HideTile::NAME => read::<tile::HideTile>(arguments),
        tile::ShowTile::NAME => read::<tile::ShowTile>(arguments),
        behaviour::SetBehaviour::NAME => read::<behaviour::SetBehaviour>(arguments),
        behaviour::ClearBehaviour::NAME => read::<behaviour::ClearBehaviour>(arguments),
        jukelet_api::profile::CreateProfile::NAME => {
            read::<jukelet_api::profile::CreateProfile>(arguments)
        }
        jukelet_api::profile::UpdateProfile::NAME => {
            read::<jukelet_api::profile::UpdateProfile>(arguments)
        }
        jukelet_api::profile::RemoveProfile::NAME => {
            read::<jukelet_api::profile::RemoveProfile>(arguments)
        }
        jukelet_api::profile::AttachScreen::NAME => {
            read::<jukelet_api::profile::AttachScreen>(arguments)
        }
        jukelet_api::profile::DetachScreen::NAME => {
            read::<jukelet_api::profile::DetachScreen>(arguments)
        }
        jukelet_api::profile::SetHome::NAME => read::<jukelet_api::profile::SetHome>(arguments),
        jukelet_api::item::UpdateItem::NAME => read::<jukelet_api::item::UpdateItem>(arguments),
        jukelet_api::collection::CreateCollection::NAME => {
            read::<jukelet_api::collection::CreateCollection>(arguments)
        }
        jukelet_api::collection::AddToCollection::NAME => {
            read::<jukelet_api::collection::AddToCollection>(arguments)
        }
        jukelet_api::collection::RemoveFromCollection::NAME => {
            read::<jukelet_api::collection::RemoveFromCollection>(arguments)
        }
        jukelet_api::collection::MoveInCollection::NAME => {
            read::<jukelet_api::collection::MoveInCollection>(arguments)
        }
        jukelet_api::collection::RemoveCollection::NAME => {
            read::<jukelet_api::collection::RemoveCollection>(arguments)
        }
        jukelet_api::rule::AddRule::NAME => read::<jukelet_api::rule::AddRule>(arguments),
        jukelet_api::rule::UpdateRule::NAME => read::<jukelet_api::rule::UpdateRule>(arguments),
        jukelet_api::rule::RemoveRule::NAME => read::<jukelet_api::rule::RemoveRule>(arguments),
        _ => return None,
    })
}

/// Why the call `name` with `arguments` is not kept for a person: a change of the configuration that sets what can grant
/// access, as a password in a plugin's settings or a header of an HTTP request, would be kept and shown as it was sent,
/// in the WebUI and to whoever lists what waits, though `config.get` shows it to nobody. A person writes such a value,
/// signed in, as the person writes a secret.
fn carries_access(name: &str, arguments: &Value) -> Option<Error> {
    if name != jukelet_api::config::Change::NAME {
        return None;
    }
    let change: jukelet_api::config::Change = serde_json::from_value(arguments.clone()).ok()?;
    let carries = (change.edits.iter()).any(|edit| match edit {
        jukelet_api::config::Edit::Set { path, value } => {
            crate::config::withheld::grants_access(path, value)
        }
        jukelet_api::config::Edit::Drop { .. } => false,
    });
    carries.then(|| Error {
        kind: ErrorKind::Permission,
        message: "a change that sets what can grant access, as a password, a token or a key in a plugin's settings, a \
                  header of a request or an address with a password in it, is made by a person signed in to the WebUI, \
                  never kept for one: it would be shown as it was sent"
            .into(),
        reason: Some("person-needed".into()),
    })
}

/// `confirmation.list`: the calls `caller` may see, the oldest first; `asked` says which token's secret it carries.
pub(super) fn list(api: &Api, caller: &Caller, asked: &Asked, query: &List) -> Listed {
    tidied(api);
    let bearer = asked.bearer.as_deref().map(Hashed::of);
    let mut kept = api.confirmations.lock();
    Listed {
        confirmations: (kept.iter_mut())
            .filter(|call| call.seen_by(caller, bearer.as_ref()))
            .filter(|call| query.id.as_ref().is_none_or(|id| *id == call.id))
            .map(|call| {
                if over(call.state) && call.asked_by(caller, bearer.as_ref()) {
                    call.fetched = true;
                }
                call.told(caller, bearer.as_ref())
            })
            .collect(),
    }
}

/// Why `caller` may not answer a call that waits: only a signed-in person, in a session, does.
fn person_needed(caller: &Caller) -> Option<Error> {
    (caller.token().is_some() || caller.session().is_none() || caller.user_name().is_none()).then(
        || Error {
            kind: ErrorKind::Permission,
            message: "only a signed-in person answers a call that waits for a person: not a token, and not a program \
                      that has not signed in"
                .into(),
            reason: Some("person-needed".into()),
        },
    )
}

fn no_such(id: &str) -> Response {
    super::failure(
        ErrorKind::Validation,
        "no-such-confirmation",
        &format!("no call waits or waited for a person as '{id}'"),
    )
}

fn not_pending(call: &Kept) -> Response {
    super::failure(
        ErrorKind::Conflict,
        "not-pending",
        &format!(
            "'{}' no longer waits for a person: it is {:?}",
            call.id, call.state
        ),
    )
}

/// Takes the call `id` that waits, for `caller` to answer, and marks it as `state`; or the answer why not.
fn take(api: &Api, caller: &Caller, id: &str, state: State) -> Result<Kept, Box<Response>> {
    if let Some(refused) = person_needed(caller) {
        return Err(Box::new(respond(&refused)));
    }
    tidied(api);
    let mut kept = api.confirmations.lock();
    // Only a person answers, so no token's secret decides what the caller sees.
    let Some(call) = (kept.iter_mut()).find(|call| call.id == id && call.seen_by(caller, None))
    else {
        return Err(Box::new(no_such(id)));
    };
    if call.state != State::Pending {
        return Err(Box::new(not_pending(call)));
    }
    // Who may not make the command may not approve it; the call waits on.
    if state == State::Approved {
        let permission = crate::permissions::of(&call.operation).map(|(_, permission)| permission);
        let refused = permission.and_then(|permission| {
            crate::permissions::permit(caller, &call.operation, permission, None).err()
        });
        if let Some(refused) = refused {
            return Err(Box::new(respond(&refused)));
        }
    }
    call.state = state;
    call.decided_by = caller.user_name().map(str::to_owned);
    call.decided = Some((api.access.clock.instant(), api.access.clock.unix()));
    Ok(call.clone())
}

/// Puts `call` back as it is now in the table, by its identifier.
fn put(api: &Api, call: &Kept) {
    let mut kept = api.confirmations.lock();
    if let Some(found) = kept.iter_mut().find(|found| found.id == call.id) {
        *found = call.clone();
    }
}

/// Why an assistant's call `call` would not be made for it now, as the token `token` asks the node: the guard of
/// private profiles of MCP's server ([`crate::mcp::Server::refused_now`]), asked again as when the call was made.
async fn assistant_refuses(
    api: &Api,
    token: &Caller,
    asked: &Asked,
    call: &Kept,
) -> Option<&'static str> {
    let handle = tokio::runtime::Handle::current();
    let (api, token, asked) = (api.clone(), token.clone(), asked.clone());
    let (operation, arguments) = (call.operation.clone(), call.arguments.clone());
    let checked = tokio::task::spawn_blocking(move || {
        let ask: crate::mcp::Ask = Box::new(move |operation| {
            handle.block_on(super::mcp::operate(&api, &token, &asked, operation))
        });
        crate::mcp::Server::with_token(ask).refused_now(&operation, &arguments)
    })
    .await;
    checked.unwrap_or(Some(
        "Not done: whether the station listens as a private profile could not be asked.",
    ))
}

/// `confirmation.approve`: makes the call `id` as the token sent it, once `caller`, a signed-in person who may make
/// it, approves it; answers the confirmation with what came of it, without the call's answer, which is the token's.
pub(super) async fn approve(api: &Api, caller: &Caller, asked: &Asked, id: &str) -> Response {
    let call = match take(api, caller, id, State::Approved) {
        Ok(call) => call,
        Err(refused) => return *refused,
    };
    // Once approved, the call is made to its end in a task of its own, which the person's request does not cancel: a
    // request dropped midway, as by a page closed or a connection lost, would otherwise leave the call approved and
    // neither made nor ended, kept for ever with its place taken.
    let id = call.id.clone();
    let (owned, person, from) = (api.clone(), caller.clone(), asked.clone());
    let made = tokio::spawn(decide(owned, person, from, call));
    match made.await {
        Ok(Some(call)) => Json(call.told(caller, None)).into_response(),
        Ok(None) => not_traced(),
        Err(stopped) => {
            let mut kept = api.confirmations.lock();
            let found = kept.iter_mut().find(|call| call.id == id);
            let call = found.filter(|call| call.state == State::Approved);
            let Some(call) = call else {
                return no_such(&id);
            };
            call.state = State::Failed;
            call.error = Some(Error {
                kind: ErrorKind::Unavailable,
                message: format!("the call stopped before what came of it was known: {stopped}"),
                reason: Some("call-stopped".into()),
            });
            Json(call.told(caller, None)).into_response()
        }
    }
}

/// Makes the approved call `call` as [`approve`] says, and keeps and answers what came of it; or puts it back as
/// waiting, and answers none, where the trail does not take its approval.
///
/// Its future is named, not inferred, as one sent between threads: the call it makes may be an approval again, whose
/// future would otherwise be part of its own.
fn decide(api: Api, caller: Caller, asked: Asked, call: Kept) -> Decided {
    Box::pin(async move { decided(&api, &caller, &asked, call).await })
}

/// What [`decide`] answers.
type Decided = std::pin::Pin<Box<dyn std::future::Future<Output = Option<Kept>> + Send>>;

async fn decided(api: &Api, caller: &Caller, asked: &Asked, mut call: Kept) -> Option<Kept> {
    let what = Audited::ConfirmationApproved {
        id: call.id.clone(),
        operation: call.operation.clone(),
    };
    if !audited(api, caller, what).await {
        call.state = State::Pending;
        call.decided_by = None;
        call.decided = None;
        put(api, &call);
        return None;
    }
    // The token's caller as the token and its user are now: a token revoked or ended meanwhile makes nothing.
    let made = token_caller(api, &call.hashed)
        .await
        .and_then(|token| match token {
            Some(token) => (token.confirmed_by(caller))
                .map(|token| token.confirming(call.target.clone()))
                .map_err(|cannot| Error {
                kind: ErrorKind::Permission,
                message: format!(
                    "the call acts as the profile '{}', which the person who approved it may not act as",
                    cannot.0
                ),
                reason: Some("token-cannot-act".into()),
            }),
            None => Err(Error {
                kind: ErrorKind::Validation,
                message: "the token that asked has ended or was revoked, so nothing was made".into(),
                reason: Some("token-not-valid".into()),
            }),
        });
    let response = match made {
        Ok(token) => {
            // The call goes the way the token's went, as the token, with nothing of the person's request but who the
            // token's user is; its body is the one the token sent, and it is made for an assistant where the token's
            // was, so that its answer is judged as for one (`judged-for-assistant`).
            let replay = Asked {
                from: asked.from,
                token: None,
                user: None,
                bearer: None,
                device: None,
                secure: false,
                this_machine: false,
                origin: None,
                assistant: call.assistant,
            };
            // A call an assistant made passed the guards of private profiles when it was made, and is held to them
            // again now: the station it acts on may listen as a private profile by now.
            let refused = match call.assistant {
                true => assistant_refuses(api, &token, &replay, &call).await,
                false => None,
            };
            if let Some(why) = refused {
                call.state = State::Failed;
                call.error = Some(Error {
                    kind: ErrorKind::Permission,
                    message: why.to_owned(),
                    reason: Some("private-profile".into()),
                });
                put(api, &call);
                return Some(call);
            }
            Some(make(api, &token, &replay, &call.operation, &call.arguments).await)
        }
        Err(error) => {
            call.state = State::Failed;
            call.error = Some(error);
            None
        }
    };
    if let Some((status, answer)) = response {
        match status == StatusCode::OK {
            true => {
                call.state = State::Done;
                call.result = Some(answer);
            }
            false => {
                call.state = State::Failed;
                call.error = Some(serde_json::from_value(answer).unwrap_or_else(|_| Error {
                    kind: ErrorKind::Unavailable,
                    message: format!("the node answered {status} without an error of its API"),
                    reason: None,
                }));
            }
        }
    }
    put(api, &call);
    Some(call)
}

/// Makes the command `operation` with `arguments` as `token`, the way `replay` says, and answers its status and its
/// answer.
///
/// A deletion of a history is made whole: one call deletes a bounded part and says where to go on, and the deletion
/// goes on from there, part after part, until nothing is left, and answers what all its parts deleted. So the person
/// confirms one deletion, of the profile and the period they were shown, and no part of it waits for them again. A part
/// that deleted nothing ends it where it is, and its answer says where to go on. A part that fails ends it too, and
/// says how much the parts before it deleted.
async fn make(
    api: &Api,
    token: &Caller,
    replay: &Asked,
    operation: &str,
    arguments: &Value,
) -> (StatusCode, Value) {
    let mut arguments = arguments.clone();
    let mut whole: Option<Deleted> = None;
    loop {
        let body = axum::body::Body::from(arguments.to_string());
        // Boxed: the route of a command is the route of an approval too, though no token reaches it.
        let made = Box::pin(super::run_command(api, token, replay, operation, body)).await;
        let status = made.status();
        let answer = axum::body::to_bytes(made.into_body(), usize::MAX)
            .await
            .unwrap_or_default();
        let mut answer: Value = match answer.is_empty() {
            true => Value::Null,
            false => serde_json::from_slice(&answer).unwrap_or(Value::Null),
        };
        if operation != Delete::NAME {
            return (status, answer);
        }
        if status != StatusCode::OK {
            if let (Some(whole), Some(message)) = (&whole, answer.get_mut("message")) {
                *message = Value::from(format!(
                    "{}; the parts before deleted {} entries",
                    message.as_str().unwrap_or_default(),
                    whole.entries
                ));
            }
            return (status, answer);
        }
        let Ok(part) = serde_json::from_value::<Deleted>(answer.clone()) else {
            return (status, answer);
        };
        let sum = whole.get_or_insert(Deleted {
            entries: 0,
            days: None,
            more_after: None,
        });
        sum.entries += part.entries;
        sum.days = match (sum.days, part.days) {
            (None, None) => None,
            (before, now) => Some(before.unwrap_or(0) + now.unwrap_or(0)),
        };
        sum.more_after = part.more_after;
        let deleted = part.entries > 0 || part.days.is_some_and(|days| days > 0);
        match part.more_after {
            Some(after) if deleted => arguments["after"] = Value::from(after),
            _ => return (status, serde_json::to_value(sum).unwrap_or(Value::Null)),
        }
    }
}

/// `confirmation.deny`: says no to the call `id`, which is then never made.
pub(super) async fn deny(api: &Api, caller: &Caller, id: &str) -> Response {
    let mut call = match take(api, caller, id, State::Denied) {
        Ok(call) => call,
        Err(refused) => return *refused,
    };
    let what = Audited::ConfirmationDenied {
        id: call.id.clone(),
        operation: call.operation.clone(),
    };
    if !audited(api, caller, what).await {
        call.state = State::Pending;
        call.decided_by = None;
        call.decided = None;
        put(api, &call);
        return not_traced();
    }
    Json(call.told(caller, None)).into_response()
}

/// The caller of the token whose secret hashes to `hashed`, as the token and its user are now; none for a token that
/// ended, was revoked or lost its user.
async fn token_caller(api: &Api, hashed: &Hashed) -> Result<Option<Caller>, Error> {
    let users = api.access.users.clone();
    let hashed = hashed.clone();
    let now = api.access.clock.token_now();
    let found = tokio::task::spawn_blocking(move || users.token_hashed(&hashed, now)).await;
    let unreadable = |message: String| Error {
        kind: ErrorKind::Unavailable,
        message,
        reason: Some("users-not-kept".into()),
    };
    match found {
        Ok(Ok(Some(carried))) => Ok((carried.user.caller())
            .and_then(|caller| caller.with_token(&carried.name, &carried.limit))
            .ok()),
        Ok(Ok(None)) => Ok(None),
        Ok(Err(refused)) => Err(unreadable(format!("the tokens cannot be read: {refused}"))),
        Err(_) => Err(unreadable("the tokens could not be read".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;

    fn call(id: &str, state: State, asked: Instant) -> Kept {
        Kept {
            id: id.into(),
            operation: "station.start-mode".into(),
            arguments: serde_json::json!({ "station": "kitchen", "mode": "bedtime" }),
            user: "ada".into(),
            token: "assistant".into(),
            hashed: Hashed::of("jukelet-made-up"),
            asked,
            asked_unix: 1_800_000_000,
            state,
            decided_by: None,
            decided: None,
            result: None,
            error: None,
            assistant: false,
            target: None,
            token_ends: None,
            fetched: false,
        }
    }

    /// A call that waited too long ends, and what came of a call is forgotten once kept long enough.
    #[test]
    fn a_call_ends_unanswered_and_is_forgotten_later() {
        let start = Instant::now();
        let mut kept = vec![call("a", State::Pending, start)];
        assert!(tidy(&mut kept, start + PENDING - Duration::from_secs(1)).is_empty());
        assert_eq!(kept[0].state, State::Pending);
        let ended = tidy(&mut kept, start + PENDING);
        assert_eq!(ended, vec![("a".into(), "station.start-mode".into())]);
        assert_eq!(kept[0].state, State::Expired);
        assert_eq!(kept.len(), 1);
        tidy(&mut kept, start + PENDING + KEPT);
        assert!(kept.is_empty());
    }

    /// A call that waited too long ended when its time was up, however late that is seen.
    #[test]
    fn a_call_ends_when_its_time_is_up_however_late_that_is_seen() {
        let start = Instant::now();
        let mut kept = vec![call("a", State::Pending, start)];
        tidy(&mut kept, start + PENDING + Duration::from_secs(10 * 60));
        assert_eq!(kept[0].state, State::Expired);
        assert_eq!(
            kept[0].decided,
            Some((start + PENDING, 1_800_000_000 + PENDING.as_secs()))
        );
    }

    /// A call that was approved and is being made does not give way to a new one, nor is it forgotten while it is made,
    /// so that what comes of it, as the secret of a token it makes, is kept; what came of a call that is over gives way.
    #[test]
    fn a_call_being_made_keeps_its_place() {
        let start = Instant::now();
        let mut kept: Vec<Kept> = (0..KEPT_MOST - 1)
            .map(|n| call(&format!("w{n}"), State::Pending, start))
            .collect();
        let mut making = call("making", State::Approved, start);
        making.decided = Some((start, 0));
        kept.insert(0, making);
        assert!(!make_room(&mut kept));
        assert_eq!(kept.len(), KEPT_MOST);
        assert!(kept.iter().any(|call| call.id == "making"));
        tidy(
            &mut kept,
            start + PENDING.min(KEPT) - Duration::from_secs(1),
        );
        tidy(&mut kept, start + KEPT + KEPT);
        assert!(kept.iter().any(|call| call.id == "making"));

        let mut kept: Vec<Kept> = (0..KEPT_MOST - 1)
            .map(|n| call(&format!("w{n}"), State::Pending, start))
            .collect();
        let mut done = call("done", State::Done, start);
        done.fetched = true;
        kept.insert(1, done);
        assert!(make_room(&mut kept));
        assert!(!kept.iter().any(|call| call.id == "done"));
    }

    /// Every command a token's call waits for a person by its name is read as it is read when it is made, so that a body
    /// it could not read is answered so at once and not kept.
    #[test]
    fn every_command_that_waits_by_its_name_is_read_before_it_is_kept() {
        let waiting = (jukelet_api::document::by_token().into_iter())
            .filter(|(_, by_token)| *by_token == jukelet_api::ByToken::Confirmed)
            .filter(|(name, _)| {
                crate::permissions::of(name)
                    .is_some_and(|(kind, _)| kind == jukelet_api::Kind::Command)
            });
        for (name, _) in waiting {
            assert!(readable(name, &Value::Null).is_some(), "{name} is not read");
        }
        let wrong = serde_json::json!({ "station": "kitchen", "mood": "bedtime" });
        assert!(matches!(
            readable("station.start-mode", &wrong),
            Some(Err(_))
        ));
    }

    /// What a made call answered, as a new token's secret, or why it failed, does not give way to the calls of others
    /// before the token that asked was told it: a full table then takes no more calls. What was not made gives way.
    #[test]
    fn what_a_token_has_not_learned_does_not_give_way() {
        let start = Instant::now();
        let full = |last: Kept| -> Vec<Kept> {
            let mut kept: Vec<Kept> = (0..KEPT_MOST - 1)
                .map(|n| call(&format!("w{n}"), State::Pending, start))
                .collect();
            kept.insert(0, last);
            kept
        };
        for state in [State::Done, State::Failed] {
            let mut made = call("made", state, start);
            made.decided = Some((start, 0));
            made.result = Some(serde_json::json!({ "secret": "jukelet-made-up" }));
            let mut kept = full(made);
            assert!(!make_room(&mut kept), "{state:?}");
            assert!(kept.iter().any(|call| call.id == "made"), "{state:?}");
            kept[0].fetched = true;
            assert!(make_room(&mut kept), "{state:?}");
            assert!(!kept.iter().any(|call| call.id == "made"), "{state:?}");
        }
        for state in [State::Denied, State::Expired] {
            let mut kept = full(call("ended", state, start));
            assert!(make_room(&mut kept), "{state:?}");
        }
    }

    /// Only the token that asked is given what the call answered, and another token of its user does not see it.
    #[test]
    fn only_the_token_that_asked_is_given_the_answer() {
        let mut done = call("a", State::Done, Instant::now());
        done.result = Some(serde_json::json!({ "secret": "jukelet-made-up" }));
        let user = |name: &str, role| {
            Caller::user(name, role, None, Default::default(), Default::default()).unwrap()
        };
        let ada = user("ada", crate::caller::Role::Member);
        let token = (ada.clone())
            .with_token("assistant", &crate::caller::Grants::every())
            .unwrap();
        let other = (ada.clone())
            .with_token("other", &crate::caller::Grants::every())
            .unwrap();
        let bob = user("bob", crate::caller::Role::Member);
        let admin = user("eve", crate::caller::Role::Administrator);
        let asked = Hashed::of("jukelet-made-up");
        let another = Hashed::of("jukelet-made-up-too");
        assert!(done.told(&token, Some(&asked)).result.is_some());
        assert!(done.told(&ada, None).result.is_none());
        assert!(done.seen_by(&ada, None) && done.seen_by(&admin, None));
        assert!(done.seen_by(&token, Some(&asked)));
        assert!(!done.seen_by(&other, Some(&another)) && !done.seen_by(&bob, None));
        // A token of the same name and user, made after the one that asked was revoked, carries another secret: it is
        // not the token that asked, and is neither shown the call nor given its answer.
        assert!(!done.seen_by(&token, Some(&another)));
        assert!(done.told(&token, Some(&another)).result.is_none());
        assert!(!done.seen_by(&token, None));
    }

    /// An approval whose request is dropped while the call is made, as when the person's page is closed, still makes
    /// the call to its end: it does not stay approved, neither made nor ended, for ever.
    #[tokio::test]
    async fn an_approval_dropped_midway_still_ends_the_call() {
        let (node, inbox) = std::sync::mpsc::channel();
        let (changes, _) = tokio::sync::broadcast::channel(4);
        let api = super::super::callers::api(node, changes, super::super::access::Local::Trusted);
        api.confirmations
            .lock()
            .push(call("a", State::Pending, api.access.clock.instant()));
        let person = Caller::user(
            "ada",
            crate::caller::Role::Administrator,
            None,
            Default::default(),
            Default::default(),
        )
        .unwrap()
        .in_session("jukelet-made-up-session");
        let asked = Asked {
            from: "192.0.2.20".parse().unwrap(),
            token: None,
            user: None,
            bearer: None,
            device: None,
            assistant: false,
            secure: false,
            this_machine: false,
            origin: None,
        };
        // The approval goes as far as the trail, and its request is then dropped.
        let mut approval = Box::pin(approve(&api, &person, &asked, "a"));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(approval.as_mut().poll(&mut context).is_pending());
        drop(approval);
        let state = |api: &Api| api.confirmations.lock()[0].state;
        assert_eq!(state(&api), State::Approved);
        let mut written = None;
        for _ in 0..500 {
            if let Ok(Ask::Audit(_, Audited::ConfirmationApproved { .. }, answer)) =
                inbox.try_recv()
            {
                written = Some(answer);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let written = written.expect("the approval was not written to the trail");
        let _ = written.send(true);
        // The token that asked is not one of the node's, so the call fails; what matters is that it ends.
        for _ in 0..500 {
            if state(&api) != State::Approved {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(state(&api), State::Failed);
    }
}
