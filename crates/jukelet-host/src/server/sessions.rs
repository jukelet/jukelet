//! Signing in and out (ADR 0023), which the server answers itself: a session is the server's business, kept with the
//! users, and checking a password takes long enough that it must not hold up the node. The node is asked only whether
//! it waits for its first administrator.
//!
//! A password is checked, and a session opened or ended, off the server's thread, as they read and write the identity
//! data and Argon2 takes its time on purpose. Failed tries are counted ([`Throttle`](super::access::Throttle)), and
//! answered with the time to wait once there were too many.

use super::access::{self, Access, Asked, Busy, Tried};
use super::{Api, Ask, Call, UserCall, answer, ask, failure, respond};
use crate::caller::Caller;
use crate::permissions;
use crate::users::{Refused, User, valid_name};
use axum::body::Bytes;
use axum::http::HeaderValue;
use axum::http::header::SET_COOKIE;
use axum::response::{IntoResponse, Json, Response};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::session::{Session, SessionCaller, SessionSignIn};
use jukelet_api::setup::FinishSetup;
use jukelet_api::user::SetPassword;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

/// `session.sign-in`: the user of the name, if the password is its own, gets a new session and its cookie, and the
/// browser is remembered as one the user signed in on. A session the request carried is ended, so that a browser holds
/// one at a time.
///
/// A browser that brings the token of one the user signed in on before is counted apart, by that token alone: what
/// others try for the name keeps no one from signing in where it signed in before. Any other try is counted for the
/// name and for the sender, so that guessing at a name from many addresses stays as slow as from one. A name that no
/// user can have fails at once, counted for the sender only, so that what is kept of failures stays small.
pub(super) async fn sign_in(api: &Api, asked: &Asked, body: &Bytes) -> Response {
    // What a body that cannot be read says is not passed on: it may hold the password.
    let Ok(SessionSignIn { name, password }) = serde_json::from_slice::<SessionSignIn>(body) else {
        return failure(
            ErrorKind::Validation,
            "malformed",
            "the command takes `name` and `password`, each a text",
        );
    };
    let device = match &asked.device {
        Some(device) if valid_name(&name).is_ok() => match known_device(api, device, &name).await {
            Ok(device) => device,
            Err(error) => return respond(&error),
        },
        _ => None,
    };
    let tried = counted(&name, asked.from, device);
    let checking = match begin(api, &tried).await {
        Ok(checking) => checking,
        Err(wait) => return access::throttled(wait),
    };
    if valid_name(&name).is_err() {
        checking.failed(false);
        drop(checking);
        return failed(api, asked, &tried);
    }
    let users = api.access.users.clone();
    let clock = api.access.clock.clone();
    let ending = asked.token.clone();
    let brought = asked.device.clone();
    let secure = asked.secure;
    let checked = tokio::task::spawn_blocking(move || -> Result<Signed, Refused> {
        // The try is counted and ends here, with the check, so that one whose asker went away counts all the same and
        // the next waits for it.
        let checking = checking;
        let Some(user) = users.check(&name, &password)? else {
            // The count of a user's name is never taken away to make room for others; when the users cannot be read,
            // the name is taken for one.
            let user = users.get(&name).map_or(true, |user| user.is_some());
            checking.failed(user);
            return Ok(Signed::Failed);
        };
        if let Err(not) = user.caller() {
            return Ok(Signed::CannotAct(not.to_string()));
        }
        // The session the browser held ends as the new one is opened, so that a failure keeps neither or both.
        let opened = users.open_session_in_place_of(
            ending.as_deref(),
            &user.name,
            clock.unix(),
            brought.as_deref(),
            secure,
        )?;
        Ok(Signed::In(user, opened))
    })
    .await;
    match checked {
        Ok(Ok(Signed::In(user, opened))) => {
            // The count the try was made under starts again: the browser's, or the name's. The sender's goes on.
            throttle(api).succeeded(&tried[0]);
            let session = signed_in(&user, &opened.token, false);
            let response = with_cookie(
                Json(session).into_response(),
                &access::session_cookie(&opened.token, asked.secure),
            );
            with_cookie(
                response,
                &access::device_cookie(&opened.device, asked.secure),
            )
        }
        Ok(Ok(Signed::Failed)) => failed(api, asked, &tried),
        Ok(Ok(Signed::CannotAct(why))) => {
            failure(ErrorKind::Permission, "acting-profile-not-permitted", &why)
        }
        Ok(Err(refused)) => respond(&not_kept(&refused)),
        Err(_) => failure(
            ErrorKind::Unavailable,
            "users-not-kept",
            "the sign-in could not be checked",
        ),
    }
}

/// What the failures of a sign-in for `name` from `from` are counted by: the browser alone, where it brings the token of
/// one the user signed in on (`device`, the hash it is kept under); the sender alone for a name no user can have, so
/// that such a name is kept nowhere; else the name and the sender.
fn counted(name: &str, from: std::net::IpAddr, device: Option<String>) -> Vec<Tried> {
    match device {
        Some(device) => vec![Tried::Device(device)],
        None if valid_name(name).is_err() => vec![Tried::sender(from)],
        None => vec![Tried::Name(name.to_owned()), Tried::sender(from)],
    }
}

/// The answer to a failed sign-in, which the log says with its sender and how long its next try waits. The name is
/// not said: it may be a password typed into the wrong field.
fn failed(api: &Api, asked: &Asked, tried: &[Tried]) -> Response {
    let wait = throttle(api).wait(tried, api.access.clock.instant());
    let _ = api.node.send(Ask::Note(match wait {
        Some(wait) => format!(
            "a sign-in from {} failed; its next try waits {} s",
            asked.from,
            wait.as_secs().max(1)
        ),
        None => format!("a sign-in from {} failed", asked.from),
    }));
    failure(
        ErrorKind::Authentication,
        "sign-in-failed",
        "the name or the password is wrong",
    )
}

/// A try being checked. While it is, another for its name or its sender waits, so that tries made at once wait as
/// tries made one after another would; it is checked no more when this is dropped, also when whoever asked went away.
struct Checking {
    access: Arc<Access>,
    tried: Vec<Tried>,
}

impl Checking {
    /// Counts the try as failed; `user` says whether the name it tried is a user's.
    fn failed(&self, user: bool) {
        (self.access.throttle.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .failed(&self.tried, self.access.clock.instant(), user);
    }
}

impl Drop for Checking {
    fn drop(&mut self) {
        (self.access.throttle.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .end(&self.tried);
        self.access.checked.notify_waiters();
    }
}

/// Begins to check a try for `tried` once no other try for its name or its sender is being checked, waiting for those
/// that are, or says how long it must wait. Only the request waits: neither the node nor the server's thread does.
async fn begin(api: &Api, tried: &[Tried]) -> Result<Checking, Duration> {
    let access = &api.access;
    let until = access.clock.instant() + access::WAITED_AT_MOST;
    let mut waits = None;
    loop {
        // Told of every check that ends from here on, also of one that ends before this try waits.
        let mut checked = std::pin::pin!(access.checked.notified());
        checked.as_mut().enable();
        match throttle(api).begin(tried, access.clock.instant()) {
            Ok(()) => {
                return Ok(Checking {
                    access: access.clone(),
                    tried: tried.to_vec(),
                });
            }
            Err(Busy::Wait(wait)) => return Err(wait),
            Err(Busy::Checking) => {}
        }
        if waits.is_none() {
            waits = Some(Waiting::new(access).ok_or(AGAIN)?);
        }
        let left = until.saturating_duration_since(access.clock.instant());
        if left.is_zero() || tokio::time::timeout(left, checked).await.is_err() {
            return Err(AGAIN);
        }
    }
}

/// How long a try that could not wait for the others waits before it tries again.
const AGAIN: Duration = Duration::from_secs(1);

/// A try that waits for others to be checked, counted as long as it waits.
struct Waiting<'a>(&'a Access);

impl<'a> Waiting<'a> {
    /// Counts a try that waits; nothing if [`WAITING_AT_MOST`](access::WAITING_AT_MOST) wait already.
    fn new(access: &'a Access) -> Option<Self> {
        let waiting = access.waiting.fetch_add(1, Ordering::Relaxed);
        let waits = Self(access);
        (waiting < access::WAITING_AT_MOST).then_some(waits)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The hash of the browser whose token is `device`, if the user `name` signed in on it before.
async fn known_device(api: &Api, device: &str, name: &str) -> Result<Option<String>, Error> {
    let users = api.access.users.clone();
    let (device, name) = (device.to_owned(), name.to_owned());
    let now = api.access.clock.unix();
    match tokio::task::spawn_blocking(move || users.device_of(&device, &name, now)).await {
        Ok(Ok(device)) => Ok(device),
        Ok(Err(refused)) => Err(not_kept(&refused)),
        Err(_) => Err(Error {
            kind: ErrorKind::Unavailable,
            message: "the sign-in could not be checked".into(),
            reason: Some("users-not-kept".into()),
        }),
    }
}

/// What a sign-in came to.
enum Signed {
    In(User, crate::users::Opened),
    Failed,
    CannotAct(String),
}

/// `session.sign-out`: ends the session the request carries, if it carries one, and takes its cookie away.
pub(super) async fn sign_out(api: &Api, asked: &Asked) -> Response {
    if let Some(token) = asked.token.clone() {
        let users = api.access.users.clone();
        match tokio::task::spawn_blocking(move || users.end_session(&token)).await {
            Ok(Ok(_)) => {}
            Ok(Err(refused)) => return respond(&not_kept(&refused)),
            Err(_) => {
                return failure(
                    ErrorKind::Unavailable,
                    "users-not-kept",
                    "the session could not be ended",
                );
            }
        }
    }
    // Whom the node takes the caller for once it carries no session, as the guard does.
    let caller = match asked.this_machine {
        true => SessionCaller::Local,
        false => SessionCaller::Nobody,
    };
    match setup_needed(api).await {
        Ok(setup_needed) => with_cookie(
            Json(Session {
                caller,
                user: None,
                role: None,
                anti_forgery: None,
                setup_needed,
                operations: None,
            })
            .into_response(),
            &access::no_session_cookie(asked.secure),
        ),
        Err(error) => respond(&error),
    }
}

/// `session.status`: whom the node takes the caller for, with the session's anti-forgery token for a user.
pub(super) async fn status(api: &Api, caller: &Caller, asked: &Asked) -> Response {
    let setup_needed = match setup_needed(api).await {
        Ok(needed) => needed,
        Err(error) => return respond(&error),
    };
    // Someone who has not signed in is told only that: what it may call, it may call before signing in.
    let operations = (!caller.is_anonymous()).then(|| {
        (permissions::callable(caller, Some(setup_needed)).into_iter())
            .map(str::to_owned)
            .collect()
    });
    let session = match (&asked.user, &asked.token) {
        (Some(user), Some(token)) => signed_in(user, token, setup_needed),
        // A program that calls with a token is its user, and has no session to protect from forgery.
        (Some(user), None) => Session {
            anti_forgery: None,
            ..signed_in(user, "", setup_needed)
        },
        _ => Session {
            caller: match caller.is_anonymous() {
                true => SessionCaller::Nobody,
                false => SessionCaller::Local,
            },
            user: None,
            role: None,
            anti_forgery: None,
            setup_needed,
            operations: None,
        },
    };
    Json(Session {
        operations,
        ..session
    })
    .into_response()
}

/// `setup.finish`, as the node answers it; a wrong code counts as a failed try of the sender, and the first
/// administrator, once made, is signed in. The tries are counted by the sender only: the name is no user's yet, and
/// counting it would let a stranger keep the household from the name it wants.
pub(super) async fn finish_setup(
    api: &Api,
    caller: Caller,
    asked: &Asked,
    finish: FinishSetup,
) -> Response {
    let tried = [Tried::sender(asked.from)];
    let checking = match begin(api, &tried).await {
        Ok(checking) => checking,
        Err(wait) => return access::throttled(wait),
    };
    let name = finish.name.clone();
    let made = answer(api, caller, |reply| {
        Call::User(UserCall::FinishSetup(finish, reply))
    })
    .await;
    match made {
        Ok(user) => {
            drop(checking);
            let users = api.access.users.clone();
            let now = api.access.clock.unix();
            let (brought, secure) = (asked.device.clone(), asked.secure);
            let opened = tokio::task::spawn_blocking(move || {
                users.open_session(&name, now, brought.as_deref(), secure)
            })
            .await;
            let response = Json(user).into_response();
            match opened {
                Ok(Ok(opened)) => {
                    let response = with_cookie(
                        response,
                        &access::session_cookie(&opened.token, asked.secure),
                    );
                    with_cookie(
                        response,
                        &access::device_cookie(&opened.device, asked.secure),
                    )
                }
                // The administrator is made all the same; it signs in as any user does.
                problem => {
                    let problem = match problem {
                        Ok(Err(refused)) => refused.to_string(),
                        _ => "the session could not be opened".to_owned(),
                    };
                    let _ = api.node.send(Ask::Note(format!(
                        "the first administrator was made but not signed in: {problem}"
                    )));
                    response
                }
            }
        }
        Err(error) => {
            if error.reason.as_deref() == Some("setup-code-wrong") {
                checking.failed(false);
            }
            drop(checking);
            respond(&error)
        }
    }
}

/// `user.set-password`, as the node answers it. A user who sets its own password gives the one it has, which the node
/// checks; the try is counted as a sign-in's is, for the name and the sender, so that whoever has a browser left signed
/// in guesses at the password no faster there than by signing in, and a right one starts the name's count again.
pub(super) async fn set_password(
    api: &Api,
    caller: Caller,
    asked: &Asked,
    set: SetPassword,
) -> Response {
    let own = caller.user_name() == Some(set.name.as_str()) && set.current_password.is_some();
    let tried = counted(&set.name, asked.from, None);
    let checking = match own {
        true => match begin(api, &tried).await {
            Ok(checking) => Some(checking),
            Err(wait) => return access::throttled(wait),
        },
        false => None,
    };
    let set = answer(api, caller, |reply| {
        Call::User(UserCall::SetPassword(set, reply))
    })
    .await;
    if let Some(checking) = checking {
        match &set {
            Ok(_) => throttle(api).succeeded(&tried[0]),
            Err(error) if error.reason.as_deref() == Some("current-password-wrong") => {
                checking.failed(true);
            }
            Err(_) => {}
        }
    }
    match set {
        Ok(set) => Json(set).into_response(),
        Err(error) => respond(&error),
    }
}

/// The session of `user`, signed in with `token`.
fn signed_in(user: &User, token: &str, setup_needed: bool) -> Session {
    Session {
        caller: SessionCaller::User,
        user: Some(user.name.clone()),
        role: Some(user.role.into()),
        anti_forgery: Some(crate::users::anti_forgery(token)),
        setup_needed,
        operations: None,
    }
}

/// Whether the node waits for its first administrator; asking makes its setup code and says it, if it has none.
pub(super) async fn setup_needed(api: &Api) -> Result<bool, Error> {
    ask(api, Ask::SetupNeeded).await?
}

fn throttle(api: &Api) -> std::sync::MutexGuard<'_, access::Throttle> {
    (api.access.throttle.lock()).unwrap_or_else(PoisonError::into_inner)
}

/// Adds the cookie `cookie` to `response`, beside any it sets already.
fn with_cookie(mut response: Response, cookie: &str) -> Response {
    if let Ok(value) = HeaderValue::from_str(cookie) {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

fn not_kept(refused: &Refused) -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: format!("the users cannot be read or kept: {refused}"),
        reason: Some("users-not-kept".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_try_is_counted_by_its_browser_or_by_its_name_and_its_sender() {
        let from: std::net::IpAddr = "192.0.2.4".parse().unwrap();
        let sender = Tried::sender(from);
        assert_eq!(
            counted("ada", from, Some("a".repeat(64))),
            [Tried::Device("a".repeat(64))]
        );
        assert_eq!(
            counted("ada", from, None),
            [Tried::Name("ada".into()), sender.clone()]
        );
        // A name no user can have is kept nowhere: neither a long one nor one of characters a name does not have.
        assert_eq!(
            counted(&"a".repeat(1000), from, None),
            counted("Ada!", from, None)
        );
        assert_eq!(counted("Ada Lovelace!", from, None), [sender]);
    }
}
