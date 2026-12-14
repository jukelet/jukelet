//! Who may reach the API, and as whom it asks (ADR 0023, NF-SEC-2, NF-SEC-3, NF-SEC-6, NF-SEC-8).
//!
//! Every request passes [`guard`] before anything else reads it. The guard refuses what does not come from this
//! machine or its local network, what a proxy passed on, and what a page of another site makes a browser send; then it
//! finds the caller: a program that calls with a token by the token's secret in `Authorization`, a signed-in user by
//! the cookie of its session, a program of this machine that did not sign in, or nobody. What the caller may do is
//! decided by the operation (`crate::permissions`).
//!
//! Failed sign-ins and failed entries of the setup code are counted in memory ([`Throttle`]): by the browser, where it
//! brings the token of one the user signed in on before, else by the name and by the sender. A secret that is no
//! token's is counted by the sender alone. After a few, more tries are refused for a time that grows with each failure,
//! without the node or the server waiting for anything.

use super::{Api, Ask};
use crate::caller::Caller;
use crate::users::{Carried, Session, Users};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE, HOST, ORIGIN, SET_COOKIE, UPGRADE};
use axum::http::{HeaderMap, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::session::{ANTI_FORGERY, COOKIE as SESSION_COOKIE, DEVICE_COOKIE, SessionSignIn};
use jukelet_api::setup::FinishSetup;
use jukelet_api::{Operation, VERSION};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// How a program of this machine that did not sign in is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Local {
    /// As [`Caller::local`], which may do everything: who has the machine has the configuration and the identity data.
    #[default]
    Trusted,
    /// As nobody, as a sender of the local network is: it signs in as everyone does. For a test of the sign-in in a
    /// browser on this machine.
    SignsIn,
}

/// The clock by which the API counts failed sign-ins, how long a try waits for another to be checked, and the time
/// sessions and browsers were last used: the system's, or one that stands still until it is moved, so that a test says
/// what time it is rather than waiting for it. A stream looks at once at whether it may go on each time a held clock is
/// moved, as it does now and then by the system's.
///
/// Tokens are judged by the node's time instead, as the node's thread tells it ([`AccessClock::tell`]), so that a
/// system clock that jumps does not end them; a held clock judges them by its own time.
#[derive(Debug, Clone, Default)]
pub struct AccessClock {
    held: Option<Arc<HeldClock>>,
    /// The node's time for tokens, in seconds since 1970, as its thread last told it, and when: none before.
    told: Arc<Mutex<Option<(u64, Instant)>>>,
}

/// A clock a test holds: the time it stands at, and how many times it was moved.
#[derive(Debug)]
struct HeldClock {
    at: Mutex<Held>,
    moved: tokio::sync::watch::Sender<u64>,
}

/// The time a held clock stands at.
#[derive(Debug, Clone, Copy)]
struct Held {
    instant: Instant,
    unix: u64,
}

impl AccessClock {
    /// The system's clock.
    pub fn system() -> Self {
        Self::default()
    }

    /// A clock that stands at the system's time now, in seconds since 1970 at `unix` where it is given, until
    /// [`advance`](Self::advance) moves it.
    pub fn held(unix: Option<u64>) -> Self {
        let held = Held {
            instant: Instant::now(),
            unix: unix.unwrap_or_else(system_now),
        };
        Self {
            held: Some(Arc::new(HeldClock {
                at: Mutex::new(held),
                moved: tokio::sync::watch::channel(0).0,
            })),
            told: Arc::default(),
        }
    }

    /// Moves a held clock on by `by`; the system's goes on by itself.
    pub fn advance(&self, by: Duration) {
        if let Some(clock) = &self.held {
            {
                let mut held = clock.at.lock().unwrap_or_else(PoisonError::into_inner);
                held.instant += by;
                held.unix += by.as_secs();
            }
            clock.moved.send_modify(|moves| *moves += 1);
        }
    }

    /// The time a held clock stands at; none for the system's.
    fn standing(&self) -> Option<Held> {
        (self.held.as_ref()).map(|clock| *clock.at.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The time now, as the throttle counts it.
    pub(super) fn instant(&self) -> Instant {
        self.standing()
            .map_or_else(Instant::now, |held| held.instant)
    }

    /// The time now, in seconds since 1970, as sessions are kept.
    pub fn unix(&self) -> u64 {
        self.standing().map_or_else(system_now, |held| held.unix)
    }

    /// Each move of a held clock, from now on; none for the system's.
    pub(super) fn moves(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        (self.held.as_ref()).map(|clock| clock.moved.subscribe())
    }

    /// Tells the node's time for tokens, from the node's thread.
    pub(super) fn tell(&self, at: crate::users::TokenTime) {
        *self.told.lock().unwrap_or_else(PoisonError::into_inner) = Some((at.now, Instant::now()));
    }

    /// The time now, in seconds since 1970, as tokens are judged: the node's, moved on by the time since its thread
    /// told it, or the held clock's; the system's before the node told any.
    pub(super) fn token_now(&self) -> u64 {
        if let Some(held) = self.standing() {
            return held.unix;
        }
        match *self.told.lock().unwrap_or_else(PoisonError::into_inner) {
            Some((now, told)) => now.saturating_add(told.elapsed().as_secs()),
            None => system_now(),
        }
    }
}

/// The system's time now, in seconds since 1970.
fn system_now() -> u64 {
    (SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)).map_or(0, |since| since.as_secs())
}

/// What the server knows of who may reach it and whom it serves.
pub(super) struct Access {
    /// Where the users and their sessions are kept: those of the node.
    pub(super) users: Users,
    /// The port the API listens on, which a request's `Host` must name.
    pub(super) port: u16,
    pub(super) local: Local,
    pub(super) network: Network,
    pub(super) throttle: Mutex<Throttle>,
    /// What time the throttle and the sessions take it to be.
    pub(super) clock: AccessClock,
    /// Told whenever the check of a try ends, for the tries that wait for it.
    pub(super) checked: tokio::sync::Notify,
    /// How many tries wait for another to be checked now.
    pub(super) waiting: std::sync::atomic::AtomicUsize,
    /// When each refusal was last said in the log, by its reason and its sender, so that one sender trying again and
    /// again fills no log.
    refusals: Mutex<HashMap<(&'static str, IpAddr), Instant>>,
}

impl Access {
    pub(super) fn new(
        users: Users,
        port: u16,
        local: Local,
        network: Network,
        clock: AccessClock,
    ) -> Self {
        Self {
            users,
            port,
            local,
            network,
            throttle: Mutex::new(Throttle::default()),
            clock,
            checked: tokio::sync::Notify::new(),
            waiting: std::sync::atomic::AtomicUsize::new(0),
            refusals: Mutex::new(HashMap::new()),
        }
    }
}

/// What the guard found out about a request, for the operations that sign in and out.
#[derive(Debug, Clone)]
pub(super) struct Asked {
    /// The sender's address.
    pub(super) from: IpAddr,
    /// The token of the session the request carries, if it is one that has not ended.
    pub(super) token: Option<String>,
    /// The user of that session, or of the token the request carries.
    pub(super) user: Option<crate::users::User>,
    /// The secret of the token the request carries, if it carries one that the node knows, so that a stream opened with
    /// it ends once the token or its user no longer allow it.
    pub(super) bearer: Option<String>,
    /// The token of the browser's cookie, which names it as one a user signed in on; sent with the sign-in only.
    pub(super) device: Option<String>,
    /// Whether the request says it is sent for an assistant over MCP ([`crate::mcp::VIA_HEADER`]), as both of MCP's
    /// transports send theirs: a call of it that waits for a person is held to the assistant's guards again when it
    /// is approved. What a request says of itself here only adds a check, so it is taken as it is.
    pub(super) assistant: bool,
    /// Whether the page that asks was loaded over HTTPS, as its `Origin` or its session says, so that a cookie is set
    /// for HTTPS only.
    pub(super) secure: bool,
    /// Whether the request is taken for a program of this machine when it carries no session, as the guard takes it:
    /// so a sign-out says whom the node takes the caller for afterwards.
    pub(super) this_machine: bool,
    /// The origin of the page that asks, as its `Origin` says, which the guard found to be the node's own.
    pub(super) origin: Option<String>,
}

/// How long a refusal of one sender is not said again in the log.
const SAID_AGAIN_AFTER: Duration = Duration::from_secs(60);

/// How many refusals are remembered for [`SAID_AGAIN_AFTER`]; when there are more, they are forgotten.
const REFUSALS_KEPT: usize = 1024;

/// Lets through what may reach the API and says who asks; refuses everything else, and says so in the log (NF-SEC-8):
///
/// - **From far away.** The sender must be this machine, an address of a link (link-local), or on a network one of
///   this machine's interfaces is on. A router that forwards a port and rewrites the sender's address, or a proxy on
///   this machine, makes a far sender look local (threat model 4.10).
/// - **Passed on by a proxy** (ADR 0023): a request with a forwarding header (`Forwarded`, `X-Forwarded-For` and the
///   like) is refused, as no proxy can be configured. A proxy that sends none of these cannot be told from its machine.
/// - **Made by a page of another site** (NF-SEC-3). A page of another site can make a browser call this server in two
///   ways. It can address the node directly; the browser then names that site in `Origin`. Or it can make its own name
///   resolve to the node (DNS rebinding); the browser then names the site in `Host`. So `Host` must be a name or an
///   address of the local network with the port the server listens on, and `Origin`, where a browser sends one, must
///   be `Host` itself. A command of a session must come with `Origin` and with the session's anti-forgery token, which
///   only a page of the node can read; a cookie that is `SameSite=Strict` is not sent by a page of another site either.
///
/// The caller is the user of the token whose secret the request carries as `Authorization: Bearer <secret>`, within
/// what the token gives, if it carries one: a token that is none, has ended or was revoked is refused, and so is one
/// whose user acts as a profile the token may not act as. Else it is the user of the session the request's cookie
/// names, if it has not ended; else a program of this machine, [`Caller::local`], for a sender on this machine; else
/// nobody, [`Caller::anonymous`]. A request that carries a token is no session's: its cookie is not read.
pub(super) async fn guard(State(api): State<Api>, mut request: Request, next: Next) -> Response {
    let access = &api.access;
    let from = (request.extensions().get::<ConnectInfo<SocketAddr>>())
        .map(|ConnectInfo(from)| from.ip().to_canonical());
    let Some(from) = from else {
        return refuse(
            &api,
            None,
            "not-local",
            "the API answers no sender it does not know",
        );
    };
    let headers = request.headers();
    if forwarded(headers) {
        return refuse(
            &api,
            Some(from),
            "forwarded",
            "the API answers no request that a proxy passed on",
        );
    }
    if !access.network.reaches(from) {
        return refuse(
            &api,
            Some(from),
            "not-local",
            "the API answers this machine and its local network only",
        );
    }
    let host = (headers.get(HOST)).and_then(|host| host.to_str().ok());
    let Some(host) =
        host.filter(|host| host_allowed(host, access.port, |ip| access.network.own(ip)))
    else {
        return refuse(
            &api,
            Some(from),
            "foreign-origin",
            "the API answers requests to a name or an address of the local network, at its own port",
        );
    };
    let origin = (headers.get(ORIGIN)).and_then(|origin| origin.to_str().ok());
    let secure = match origin {
        None => false,
        Some(origin) => match same_origin(origin, host) {
            Some(secure) => secure,
            None => {
                return refuse(
                    &api,
                    Some(from),
                    "foreign-origin",
                    "the API answers no page of another site",
                );
            }
        },
    };

    // Pages and their files are anyone's; the API, MCP and media need a caller, found from a token or a session.
    let path = request.uri().path();
    let needs_caller =
        path.starts_with("/api/") || path.starts_with("/media/") || path == super::mcp::PATH;
    let (token, token_user, bearer) = match needs_caller {
        true => match token_caller(&api, request.headers(), from).await {
            Ok(Some((caller, user, secret))) => (Some(caller), Some(user), Some(secret)),
            Ok(None) => (None, None, None),
            Err(refused) => return *refused,
        },
        false => (None, None, None),
    };
    let cookie = cookie(request.headers()).filter(|_| token.is_none());
    let session = match (&cookie, needs_caller) {
        (Some(token), true) => match session(access, token).await {
            Ok(session) => session,
            Err(error) => return super::respond(&error),
        },
        _ => None,
    };
    // A session whose user cannot act now, as one whose acting profile it may no longer act as, is taken for none: its
    // cookie is taken away as a stale one is, and the user signs in again, which says why it cannot.
    let session = session.and_then(|session| {
        let caller = session.user.caller().ok()?;
        Some((caller.in_session(session.hash.clone()), session))
    });
    // A program of this machine asks for the node under `localhost` or an address of loopback. A request from this
    // machine under another name was passed on by something that serves others, as a reverse proxy: it signs in.
    let machine = from.is_loopback() && loopback_host(host);
    let this_machine = machine && access.local == Local::Trusted;
    let (caller, session) = match (token, session) {
        (Some(caller), _) => (caller, None),
        (None, Some((caller, session))) => (caller, Some(session)),
        (None, None) if this_machine => (Caller::local(), None),
        (None, None) => (Caller::anonymous(), None),
    };
    if let (Some(token), Some(_)) = (&cookie, &session) {
        let upgrade = request.headers().contains_key(UPGRADE);
        // A sign-in may come from a page that does not know the session the browser holds, as one another tab began,
        // and so not its token: it comes from the node's own page all the same.
        let signing_in = request.method() == Method::POST && signs_in(request.uri().path());
        // What a session sends of its own accord: a command with the token only its page reads, and the stream from
        // its page. Both name the page in `Origin`, which a browser always sends with them.
        let forged = match (request.method() == Method::POST, upgrade) {
            (true, _) if signing_in => origin.is_none(),
            (true, _) => {
                let sent =
                    (request.headers().get(ANTI_FORGERY)).and_then(|sent| sent.to_str().ok());
                origin.is_none()
                    || !sent.is_some_and(|sent| {
                        crate::identity::same(
                            sent.as_bytes(),
                            crate::users::anti_forgery(token).as_bytes(),
                        )
                    })
            }
            (false, true) => origin.is_none(),
            (false, false) => false,
        };
        if forged {
            return refuse(
                &api,
                Some(from),
                "anti-forgery",
                "a command of a session comes from the node's page, with the session's anti-forgery token",
            );
        }
    }
    let renewed = session.as_ref().is_some_and(|session| session.renewed);
    // A request without `Origin`, as a page's own GET, does not say how its page was loaded: the session does.
    let secure = secure || session.as_ref().is_some_and(|session| session.secure);
    let stale = cookie.is_some() && needs_caller && session.is_none();
    let device = device_cookie_of(request.headers());
    let origin = origin.map(str::to_owned);
    let assistant = (request.headers().get(crate::mcp::VIA_HEADER))
        .is_some_and(|via| via.as_bytes().eq_ignore_ascii_case(b"mcp"));
    request.extensions_mut().insert(caller);
    request.extensions_mut().insert(Asked {
        from,
        token: session.as_ref().and(cookie.clone()),
        user: session.map(|session| session.user).or(token_user),
        bearer,
        device,
        secure,
        this_machine,
        origin,
        assistant,
    });
    let mut response = next.run(request).await;
    // A session used a day after it was last is kept for its whole time again, in the browser as in the node; a
    // cookie of a session that ended is taken away. An answer that sets the cookie itself, as a sign-in, is left as
    // it is.
    if !response.headers().contains_key(SET_COOKIE) {
        let set = match (renewed, stale, &cookie) {
            (true, _, Some(token)) => Some(session_cookie(token, secure)),
            (_, true, _) => Some(no_session_cookie(secure)),
            _ => None,
        };
        if let Some(value) = set.and_then(|set| HeaderValue::from_str(&set).ok()) {
            response.headers_mut().insert(SET_COOKIE, value);
        }
    }
    response
}

/// Whether `path` is that of a command that signs a browser in: `session.sign-in`, or `setup.finish`, which signs in
/// the first administrator.
fn signs_in(path: &str) -> bool {
    let command = |name| format!("/api/v{VERSION}/commands/{name}");
    path == command(SessionSignIn::NAME) || path == command(FinishSetup::NAME)
}

/// The caller of the token whose secret `headers` carry in `Authorization`, if they carry one, and its user as the user
/// is now: the caller is the user within what the token gives. A header of another scheme is no token, and leaves the
/// caller to the session or the machine.
///
/// A secret that is no token's counts as a failed try of the sender, `from`, as a failed sign-in does, and a sender
/// with too many waits before any token of its is looked at. It is not counted for a user: a wrong secret names none,
/// and whoever sends one keeps no user from signing in elsewhere.
async fn token_caller(
    api: &Api,
    headers: &HeaderMap,
    from: IpAddr,
) -> Result<Option<(Caller, crate::users::User, String)>, Box<Response>> {
    let header = (headers.get(AUTHORIZATION)).and_then(|value| value.to_str().ok());
    let Some(secret) = header.and_then(bearer) else {
        return Ok(None);
    };
    let tried = [Tried::sender(from)];
    let throttle = || (api.access.throttle.lock()).unwrap_or_else(PoisonError::into_inner);
    if let Some(wait) = throttle().wait(&tried, api.access.clock.instant()) {
        return Err(Box::new(throttled(wait)));
    }
    let users = api.access.users.clone();
    let secret = secret.to_owned();
    let now = api.access.clock.token_now();
    let found = {
        let secret = secret.clone();
        tokio::task::spawn_blocking(move || users.token(&secret, now)).await
    };
    let carried = match found {
        Ok(Ok(Some(carried))) => carried,
        Ok(Ok(None)) => {
            // A wrong secret names no user: it counts for the sender alone.
            throttle().failed(&tried, api.access.clock.instant(), false);
            let _ = api.node.send(Ask::Note(format!(
                "a request from {from} carried a token the node does not know"
            )));
            return Err(Box::new(super::failure(
                ErrorKind::Authentication,
                "token-not-valid",
                "the token is not one the node knows: it was never made, has ended or was revoked",
            )));
        }
        Ok(Err(refused)) => {
            let message = format!("the tokens cannot be read: {refused}");
            return Err(Box::new(super::respond(&not_read(&message))));
        }
        Err(_) => {
            let refused = super::respond(&not_read("the tokens could not be read"));
            return Err(Box::new(refused));
        }
    };
    let Carried { user, name, limit } = carried;
    let caller = (user.caller()).and_then(|caller| caller.with_token(&name, &limit));
    let cannot_act = |cannot: crate::caller::NotPermittedToAct| Error {
        kind: ErrorKind::Permission,
        message: format!(
            "the token '{name}' cannot act as the profile '{}' its user acts as: change the profile the user acts \
             as, or make a token that may act as it",
            cannot.0
        ),
        reason: Some("token-cannot-act".into()),
    };
    match caller {
        Ok(caller) => Ok(Some((caller, user, secret))),
        Err(cannot) => Err(Box::new(super::respond(&cannot_act(cannot)))),
    }
}

/// The secret of a value of `Authorization` of the scheme `Bearer`, which is named in any case.
fn bearer(value: &str) -> Option<&str> {
    let (scheme, secret) = value.trim().split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| secret.trim())
}

fn not_read(message: &str) -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: message.into(),
        reason: Some("users-not-kept".into()),
    }
}

/// The session of `token`, as the users have it now, read off the server's thread as it reads a file.
async fn session(access: &Access, token: &str) -> Result<Option<Session>, Error> {
    let users = access.users.clone();
    let token = token.to_owned();
    let now = access.clock.unix();
    let found = tokio::task::spawn_blocking(move || users.session(&token, now)).await;
    match found {
        Ok(Ok(session)) => Ok(session),
        Ok(Err(refused)) => Err(Error {
            kind: ErrorKind::Unavailable,
            message: format!("the sessions cannot be read: {refused}"),
            reason: Some("users-not-kept".into()),
        }),
        Err(_) => Err(Error {
            kind: ErrorKind::Unavailable,
            message: "the sessions could not be read".into(),
            reason: Some("users-not-kept".into()),
        }),
    }
}

/// Refuses a request, and says so in the log, once a minute for each sender and reason.
fn refuse(api: &Api, from: Option<IpAddr>, reason: &'static str, message: &str) -> Response {
    let sender = from.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let say = {
        let mut said = (api.access.refusals.lock()).unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let again = (said.get(&(reason, sender)))
            .is_none_or(|last| now.duration_since(*last) >= SAID_AGAIN_AFTER);
        if again {
            if said.len() >= REFUSALS_KEPT {
                said.clear();
            }
            said.insert((reason, sender), now);
        }
        again
    };
    if say {
        let who = from.map_or("a sender it does not know".to_owned(), |from| {
            from.to_string()
        });
        let _ = api.node.send(Ask::Note(format!(
            "the API refused a request from {who} ({reason}): {message}"
        )));
    }
    super::failure(ErrorKind::Permission, reason, message)
}

/// Whether a request carries a header that a proxy adds to say whom it passes a request on for.
pub(super) fn forwarded(headers: &HeaderMap) -> bool {
    headers.keys().any(|name| {
        let name = name.as_str();
        name.starts_with("x-forwarded")
            || [
                "forwarded",
                "forwarded-for",
                "via",
                "x-real-ip",
                "x-client-ip",
                "client-ip",
                "true-client-ip",
                "x-cluster-client-ip",
                "cf-connecting-ip",
                "fastly-client-ip",
                "x-original-forwarded-for",
            ]
            .contains(&name)
    })
}

/// Whether `host`, the `Host` of a request, names this server on the local network: with the port it listens on,
/// which only port 80 may leave out, and with a name or an address that is local by its form, so that a page of another
/// site that makes its own name resolve to the node is refused (DNS rebinding):
///
/// - an IP address of this machine (`own`), of loopback, of a link, or of a private range (IPv4 RFC 1918, IPv6
///   unique local);
/// - a name that public DNS does not give out: one label, as `jukelet`, or one ending in `.local`, `.lan`, `.home`,
///   `.home.arpa`, `.internal` or `.localhost`; `localhost` too.
pub(super) fn host_allowed(host: &str, port: u16, own: impl Fn(IpAddr) -> bool) -> bool {
    let (name, given) = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((address, "")) => (address, None),
            Some((address, rest)) => match rest.strip_prefix(':') {
                Some(port) => (address, Some(port)),
                None => return false,
            },
            None => return false,
        },
        None => match host.rsplit_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        },
    };
    // A name of this machine itself may come with any port, as through a tunnel that carries another port of this
    // machine, or of another, to the node's: no page of another site can make a browser send it.
    let port_matches = match given {
        Some(given) => {
            (given.parse::<u16>()).is_ok_and(|given| given == port || loopback_name(name))
                && !given.starts_with('0')
        }
        None => port == 80 || loopback_name(name),
    };
    if !port_matches {
        return false;
    }
    if host.starts_with('[') {
        return name
            .parse::<Ipv6Addr>()
            .is_ok_and(|address| local_address(IpAddr::V6(address), &own));
    }
    if let Ok(address) = name.parse::<Ipv4Addr>() {
        return local_address(IpAddr::V4(address), &own);
    }
    let name = name.to_ascii_lowercase();
    let labels_valid = name.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && (label.bytes()).all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    });
    // A name of digits and dots alone would be an address written in another way.
    let not_a_number = !(name.bytes()).all(|byte| byte.is_ascii_digit() || byte == b'.');
    let local_name = !name.contains('.')
        || [
            ".local",
            ".lan",
            ".home",
            ".home.arpa",
            ".internal",
            ".localhost",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix));
    labels_valid && not_a_number && local_name && name.len() <= 253
}

/// Whether `host`, which [`host_allowed`] let through, names this machine itself: `localhost`, or an address of
/// loopback, at any port, as through a tunnel to another port. `Origin`, where a request has one, is `host` itself, so
/// it names this machine too. The machine's own name is not one of them: on many systems it is an address of loopback
/// too, but a reverse proxy that passes on the name its clients asked for would pass that name on as well.
pub(super) fn loopback_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split_once(']').map_or(rest, |(address, _)| address),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    loopback_name(name)
}

/// Whether `name`, the name or the address of `Host` without its port, is `localhost` or an address of loopback.
fn loopback_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// Whether an address in `Host` is local by its form or one of this machine's.
fn local_address(address: IpAddr, own: &impl Fn(IpAddr) -> bool) -> bool {
    let local = match address {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
    };
    local || own(address)
}

/// Whether `origin` is the page of the server at `host`: `http://` or `https://` and `host` itself. Says whether the
/// page was loaded over HTTPS; nothing if it is another site's.
pub(super) fn same_origin(origin: &str, host: &str) -> Option<bool> {
    let (secure, rest) = match (
        origin.strip_prefix("http://"),
        origin.strip_prefix("https://"),
    ) {
        (Some(rest), _) => (false, rest),
        (_, Some(rest)) => (true, rest),
        _ => return None,
    };
    rest.eq_ignore_ascii_case(host).then_some(secure)
}

/// The token of the session cookie a request carries, if it carries one.
pub(super) fn cookie(headers: &HeaderMap) -> Option<String> {
    cookie_named(headers, SESSION_COOKIE)
}

/// The token of the browser's cookie a request carries, if it carries one.
pub(super) fn device_cookie_of(headers: &HeaderMap) -> Option<String> {
    cookie_named(headers, DEVICE_COOKIE)
}

fn cookie_named(headers: &HeaderMap, named: &str) -> Option<String> {
    (headers.get_all(COOKIE).iter())
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == named)
        .map(|(_, token)| token.trim().to_owned())
}

/// The cookie that keeps a session in the browser: HTTP-only, so that no script reads it, `SameSite=Strict`, so that
/// no page of another site makes the browser send it, for the whole node, for as long as the session lasts unused,
/// and for HTTPS only when the page was loaded over HTTPS.
pub(super) fn session_cookie(token: &str, secure: bool) -> String {
    let lasts = crate::users::SESSION_DAYS * 24 * 60 * 60;
    let secure = if secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={lasts}{secure}")
}

/// The cookie that names the browser a user signed in on: HTTP-only and `SameSite=Strict` as the session's, sent with
/// the sign-in only, kept for as long as the node remembers the browser, and for HTTPS only when the page was loaded
/// over HTTPS.
pub(super) fn device_cookie(token: &str, secure: bool) -> String {
    let lasts = crate::users::DEVICE_DAYS * 24 * 60 * 60;
    let path = format!("/api/v{VERSION}/commands/{}", SessionSignIn::NAME);
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "{DEVICE_COOKIE}={token}; HttpOnly; SameSite=Strict; Path={path}; Max-Age={lasts}{secure}"
    )
}

/// The cookie that takes a session's cookie away from the browser.
pub(super) fn no_session_cookie(secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{secure}")
}

/// The networks of this machine's interfaces, which a sender must be on: read from the system and kept for a while,
/// as an interface may come and go while the node runs; or given, for a test.
pub(super) enum Network {
    System(Mutex<Interfaces>),
    #[cfg_attr(not(test), allow(dead_code))]
    Fixed(Vec<Subnet>),
}

/// The networks of the interfaces as last read, and when.
pub(super) struct Interfaces {
    subnets: Vec<Subnet>,
    read: Option<Instant>,
}

/// An address of an interface and the length of its network's prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Subnet {
    pub(super) address: IpAddr,
    pub(super) prefix: u8,
}

/// How long the interfaces read are used before they are read again.
const INTERFACES_KEPT: Duration = Duration::from_secs(10);

/// How soon after a read a sender on no network read makes the interfaces be read again: one that is new may have come.
const INTERFACES_AGAIN: Duration = Duration::from_secs(1);

impl Network {
    /// This machine's interfaces, read from the system.
    pub(super) fn system() -> Self {
        Self::System(Mutex::new(Interfaces {
            subnets: Vec::new(),
            read: None,
        }))
    }

    /// The networks of the interfaces now; `missing` says that the last read did not have what was looked for.
    fn subnets(&self, missing: impl Fn(&[Subnet]) -> bool) -> Vec<Subnet> {
        match self {
            Self::Fixed(subnets) => subnets.clone(),
            Self::System(interfaces) => {
                let mut interfaces = interfaces.lock().unwrap_or_else(PoisonError::into_inner);
                let now = Instant::now();
                let stale = interfaces.read.is_none_or(|read| {
                    let since = now.duration_since(read);
                    since >= INTERFACES_KEPT
                        || (since >= INTERFACES_AGAIN && missing(&interfaces.subnets))
                });
                if stale {
                    interfaces.subnets = read_subnets();
                    interfaces.read = Some(now);
                }
                interfaces.subnets.clone()
            }
        }
    }

    /// Whether a sender at `from` may reach the API: this machine, a link, or a network of an interface.
    pub(super) fn reaches(&self, from: IpAddr) -> bool {
        let from = from.to_canonical();
        if from.is_loopback() || link_local(from) {
            return true;
        }
        let on = |subnets: &[Subnet]| subnets.iter().any(|subnet| subnet.contains(from));
        on(&self.subnets(|subnets| !on(subnets)))
    }

    /// Whether `address` is one of this machine's.
    fn own(&self, address: IpAddr) -> bool {
        let is = |subnets: &[Subnet]| subnets.iter().any(|subnet| subnet.address == address);
        is(&self.subnets(|subnets| !is(subnets)))
    }

    /// The networks taken as local now, besides loopback and link-local, as `192.168.1.0/24`.
    pub(super) fn local(&self) -> Vec<String> {
        let mut networks: Vec<String> = (self.subnets(|_| false).iter())
            .filter(|subnet| !subnet.address.is_loopback() && !link_local(subnet.address))
            .map(|subnet| subnet.to_string())
            .collect();
        networks.sort();
        networks.dedup();
        networks
    }
}

impl std::fmt::Display for Subnet {
    /// The network, as `192.168.1.0/24` or `2001:db8:1:2::/64`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let network = match self.address {
            IpAddr::V4(address) => {
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix.min(32)))
                    .unwrap_or(0);
                IpAddr::V4(Ipv4Addr::from(u32::from(address) & mask))
            }
            IpAddr::V6(address) => {
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(self.prefix.min(128)))
                    .unwrap_or(0);
                IpAddr::V6(Ipv6Addr::from(u128::from(address) & mask))
            }
        };
        write!(f, "{network}/{}", self.prefix)
    }
}

/// An address of an interface, as the system lists it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Listed {
    pub(super) subnet: Subnet,
    /// Whether the interface is up.
    pub(super) up: bool,
    /// Whether the interface leads to one other end, as a tunnel or a VPN does (WireGuard, Tailscale, `utun`).
    pub(super) point_to_point: bool,
}

/// The shortest prefix of a network of IPv4 taken as local; a shorter one is more than a household's.
const SHORTEST_V4: u8 = 8;

/// The shortest prefix of a network of IPv6 taken as local.
const SHORTEST_V6: u8 = 48;

/// The networks of `listed` taken as local: those of interfaces that are up and lead to a network rather than to one
/// other end, with a prefix no shorter than a household's network can have. The network of a tunnel or a VPN is a
/// network of others, as the whole of a tailnet, and one with the netmask `0.0.0.0` is the whole internet.
pub(super) fn local_subnets(listed: impl IntoIterator<Item = Listed>) -> Vec<Subnet> {
    (listed.into_iter())
        .filter(|listed| listed.up && !listed.point_to_point)
        .map(|listed| listed.subnet)
        .filter(|subnet| match subnet.address {
            IpAddr::V4(_) => subnet.prefix >= SHORTEST_V4,
            IpAddr::V6(_) => subnet.prefix >= SHORTEST_V6,
        })
        .collect()
}

impl Subnet {
    fn contains(self, address: IpAddr) -> bool {
        match (self.address, address) {
            (IpAddr::V4(network), IpAddr::V4(address)) => {
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix.min(32)))
                    .unwrap_or(0);
                u32::from(network) & mask == u32::from(address) & mask
            }
            (IpAddr::V6(network), IpAddr::V6(address)) => {
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(self.prefix.min(128)))
                    .unwrap_or(0);
                u128::from(network) & mask == u128::from(address) & mask
            }
            _ => false,
        }
    }
}

fn link_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.segments()[0] & 0xffc0 == 0xfe80,
    }
}

/// The address and the network of every interface of this machine that has an address, of those taken as local
/// ([`local_subnets`]).
#[cfg(unix)]
fn read_subnets() -> Vec<Subnet> {
    use nix::net::if_::InterfaceFlags;
    let Ok(interfaces) = nix::ifaddrs::getifaddrs() else {
        return Vec::new();
    };
    let prefix = |mask: u128| u8::try_from(mask.leading_ones()).unwrap_or(0);
    let listed = (interfaces.into_iter()).filter_map(|interface| {
        let address = interface.address?;
        let netmask = interface.netmask?;
        let subnet = match (address.as_sockaddr_in(), netmask.as_sockaddr_in()) {
            (Some(address), Some(netmask)) => Subnet {
                address: IpAddr::V4(address.ip()),
                prefix: prefix(u128::from(u32::from(netmask.ip())) << 96),
            },
            _ => {
                let (address, netmask) = (address.as_sockaddr_in6()?, netmask.as_sockaddr_in6()?);
                Subnet {
                    address: IpAddr::V6(address.ip()),
                    prefix: prefix(u128::from(netmask.ip())),
                }
            }
        };
        Some(Listed {
            subnet,
            up: interface.flags.contains(InterfaceFlags::IFF_UP),
            point_to_point: interface.flags.contains(InterfaceFlags::IFF_POINTOPOINT),
        })
    });
    local_subnets(listed)
}

/// Where the interfaces cannot be listed, the private ranges stand for the local network: IPv4 RFC 1918 and IPv6
/// unique local addresses.
#[cfg(not(unix))]
fn read_subnets() -> Vec<Subnet> {
    let v4 = |a, b, prefix| Subnet {
        address: IpAddr::V4(Ipv4Addr::new(a, b, 0, 0)),
        prefix,
    };
    vec![
        v4(10, 0, 8),
        v4(172, 16, 12),
        v4(192, 168, 16),
        Subnet {
            address: IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)),
            prefix: 7,
        },
    ]
}

/// Failed tries of a sign-in and of the setup code, counted by the name and by the sender, in memory.
///
/// The first [`FREE`] failures of a name or a sender cost nothing; after them, each failure makes the next try wait,
/// one second after the first and twice as long after each further one, up to [`LONGEST`]. A try made while it must
/// wait is refused and not counted, so that waiting is all it takes. A name or a sender is checked one try at a time: a
/// try for one being checked waits for that check to end, so that tries made at once wait as tries made one after
/// another would. A name or a sender is forgotten
/// [`FORGOTTEN`] after its last failure, and a name or a browser when it signs in. A sender is counted by its whole address, of
/// IPv6 too: every sender the API answers is on the local network, where the devices of a household share one IPv6
/// network, so that counting by the network would make one person's mistakes keep everyone waiting. A sender that
/// changes its address to try again is held back by the name it tries.
#[derive(Debug, Default)]
pub(super) struct Throttle {
    failures: HashMap<Tried, Failures>,
    /// The names and senders of the tries being checked.
    checking: HashSet<Tried>,
}

/// What failed tries are counted by.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Tried {
    /// A browser a user signed in on before, by the hash of its token, for the tries of that user on it.
    Device(String),
    Name(String),
    Sender(IpAddr),
}

#[derive(Debug, Clone, Copy)]
struct Failures {
    count: u32,
    last: Instant,
    /// Kept until it is forgotten, never taken away to make room: the count of a browser or of a user's name.
    kept: bool,
}

/// How many failures cost nothing.
pub(super) const FREE: u32 = 5;

/// The longest a try waits.
pub(super) const LONGEST: Duration = Duration::from_secs(15 * 60);

/// How long a try waits at most for others of its name or its sender to be checked; one that waited as long is refused,
/// to try again a second later.
pub(super) const WAITED_AT_MOST: Duration = Duration::from_secs(60);

/// How many tries wait at most for others to be checked; one more is refused, to try again a second later.
pub(super) const WAITING_AT_MOST: usize = 64;

/// Why a try cannot be checked now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Busy {
    /// Another try for its name or its sender is being checked: it may be checked once that check ends.
    Checking,
    /// It must wait this long, as the failures of its name or its sender say.
    Wait(Duration),
}

/// How long after its last failure a name or a sender is forgotten.
pub(super) const FORGOTTEN: Duration = Duration::from_secs(60 * 60);

/// How many senders, and how many names that are no user's, are counted at most: when there are more of one, those of
/// it that failed longest ago are forgotten. The names of users and the browsers they signed in on are never forgotten
/// to make room, so that a sender cannot clear their counts by filling the throttle; there are as many of them as
/// users, and at most [`DEVICES_PER_USER`](crate::users::DEVICES_PER_USER) browsers for each.
const COUNTED: usize = 4096;

impl Tried {
    /// A sender, by its whole address.
    pub(super) fn sender(from: IpAddr) -> Self {
        Self::Sender(from.to_canonical())
    }
}

impl Throttle {
    /// How long a try for all of `tried` must still wait at `now`; nothing if it may go on.
    pub(super) fn wait(&mut self, tried: &[Tried], now: Instant) -> Option<Duration> {
        self.forget(now);
        (tried.iter())
            .filter_map(|tried| self.failures.get(tried))
            .filter_map(|failures| {
                let wait = wait_after(failures.count);
                (failures.last + wait)
                    .checked_duration_since(now)
                    .filter(|left| !left.is_zero())
            })
            .max()
    }

    /// Counts a failed try for each of `tried` at `now`; `user` says whether the name tried is a user's.
    pub(super) fn failed(&mut self, tried: &[Tried], now: Instant, user: bool) {
        self.forget(now);
        for tried in tried {
            let kept = match tried {
                Tried::Device(_) => true,
                Tried::Name(_) => user,
                Tried::Sender(_) => false,
            };
            if !kept && !self.failures.contains_key(tried) {
                self.make_room(tried);
            }
            let failures = self.failures.entry(tried.clone()).or_insert(Failures {
                count: 0,
                last: now,
                kept,
            });
            failures.count = failures.count.saturating_add(1);
            failures.last = now;
            failures.kept = kept;
        }
    }

    /// Forgets the count of the kind of `tried` that failed longest ago, of those that are not kept, if there are
    /// [`COUNTED`] of them.
    fn make_room(&mut self, tried: &Tried) {
        let kind = std::mem::discriminant(tried);
        let alike = || {
            (self.failures.iter()).filter(|(other, failures)| {
                std::mem::discriminant(*other) == kind && !failures.kept
            })
        };
        if alike().count() < COUNTED {
            return;
        }
        let oldest = alike()
            .min_by_key(|(_, failures)| failures.last)
            .map(|(tried, _)| tried.clone());
        if let Some(oldest) = oldest {
            self.failures.remove(&oldest);
        }
    }

    /// Forgets the failures of `tried`, as when the name or the browser signed in.
    pub(super) fn succeeded(&mut self, tried: &Tried) {
        self.failures.remove(tried);
    }

    /// Begins to check a try for all of `tried` at `now`, unless another try for one of them is being checked, or it must
    /// wait as long as [`wait`](Self::wait) says.
    pub(super) fn begin(&mut self, tried: &[Tried], now: Instant) -> Result<(), Busy> {
        if tried.iter().any(|tried| self.checking.contains(tried)) {
            return Err(Busy::Checking);
        }
        if let Some(wait) = self.wait(tried, now) {
            return Err(Busy::Wait(wait));
        }
        self.checking.extend(tried.iter().cloned());
        Ok(())
    }

    /// Ends the check of a try for `tried`, whatever it came to.
    pub(super) fn end(&mut self, tried: &[Tried]) {
        for tried in tried {
            self.checking.remove(tried);
        }
    }

    fn forget(&mut self, now: Instant) {
        self.failures
            .retain(|_, failures| now.duration_since(failures.last) < FORGOTTEN);
    }
}

/// How long the next try waits after `count` failures.
fn wait_after(count: u32) -> Duration {
    match count.checked_sub(FREE) {
        None | Some(0) => Duration::ZERO,
        Some(over) => Duration::from_secs(1u64 << (over - 1).min(20)).min(LONGEST),
    }
}

/// The answer to a try that must wait: `throttled`, with the seconds to wait in `Retry-After`.
pub(super) fn throttled(wait: Duration) -> Response {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let error = Error {
        kind: ErrorKind::Throttled,
        message: format!("too many tries failed lately; try again in {seconds} s"),
        reason: Some("too-many-attempts".into()),
    };
    let mut response = super::respond(&error);
    if let Ok(value) = HeaderValue::from_str(&seconds.max(1).to_string()) {
        response
            .headers_mut()
            .insert(axum::http::header::RETRY_AFTER, value);
    }
    response.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: IpAddr) -> bool {
        false
    }

    #[test]
    fn a_host_of_this_machine_is_localhost_or_an_address_of_loopback_at_any_port() {
        for host in [
            "localhost:7878",
            "LOCALHOST:7878",
            "127.0.0.1:7878",
            "127.0.1.1:7878",
            "127.0.0.1:17878",
            "[::1]:7878",
            "[::1]:17878",
            "localhost",
            "[::1]",
        ] {
            assert!(loopback_host(host), "{host}");
            assert!(host_allowed(host, 7878, none), "{host}");
        }
        // The machine's own name is not taken for it, nor any other name or address.
        for host in [
            "pi:7878",
            "jukelet.lan:7878",
            "app.localhost:7878",
            "192.0.2.10:7878",
            "[2001:db8::1]:7878",
        ] {
            assert!(!loopback_host(host), "{host}");
        }
        // Another name or address must come with the node's port.
        for host in [
            "pi:17878",
            "jukelet.lan:17878",
            "192.0.2.10:17878",
            "localhost:07878",
        ] {
            assert!(!host_allowed(host, 7878, none), "{host}");
        }
    }

    #[test]
    fn a_host_is_a_name_or_an_address_of_the_local_network_at_the_port_listened_on() {
        for host in [
            "127.0.0.1:7878",
            "localhost:7878",
            "[::1]:7878",
            "jukelet:7878",
            "JUKELET.local:7878",
            "music.lan:7878",
            "jukebox.home:7878",
            "jukebox.home.arpa:7878",
            "node.internal:7878",
            "app.localhost:7878",
            "192.168.1.20:7878",
            "10.0.0.5:7878",
            "169.254.3.4:7878",
            "[fd12::5]:7878",
            "[fe80::1]:7878",
        ] {
            assert!(host_allowed(host, 7878, none), "{host}");
        }
        for host in [
            // Another port, or none for a server that is not on port 80, for a name that is not of this machine itself.
            "192.168.1.20:7879",
            "jukelet",
            "jukelet:07878",
            // A name that public DNS gives out, as a page of another site that resolves its name to the node.
            "evil.example:7878",
            "jukelet.local.evil.example:7878",
            "203.0.113.9:7878",
            "[2001:db8::5]:7878",
            "0.0.0.0:7878",
            // What is not a name.
            "jukelet_box:7878",
            "a..lan:7878",
            ".lan:7878",
            "[::1:7878",
            "[::1]x7878",
            "",
            ":7878",
            "3232235777:7878",
        ] {
            assert!(!host_allowed(host, 7878, none), "{host}");
        }
        // A server on port 80 is named without one.
        assert!(host_allowed("jukelet.lan", 80, none));
        assert!(host_allowed("jukelet.lan:80", 80, none));
        // An address of this machine, also a public one, as IPv6 addresses of a home often are.
        let own = |address: IpAddr| address == "2001:db8::5".parse::<IpAddr>().unwrap();
        assert!(host_allowed("[2001:db8::5]:7878", 7878, own));
        assert!(!host_allowed("[2001:db8::6]:7878", 7878, own));
    }

    #[test]
    fn an_origin_is_the_page_of_the_host_itself() {
        assert_eq!(
            same_origin("http://jukelet.lan:7878", "jukelet.lan:7878"),
            Some(false)
        );
        assert_eq!(
            same_origin("https://jukelet.lan:7878", "jukelet.lan:7878"),
            Some(true)
        );
        assert_eq!(
            same_origin("http://Jukelet.LAN:7878", "jukelet.lan:7878"),
            Some(false)
        );
        for origin in [
            "http://jukelet.lan:7879",
            "http://jukelet.lan",
            "http://evil.example",
            "null",
            "ws://jukelet.lan:7878",
            "http://jukelet.lan:7878/",
        ] {
            assert_eq!(same_origin(origin, "jukelet.lan:7878"), None, "{origin}");
        }
    }

    #[test]
    fn the_networks_of_tunnels_and_of_more_than_a_household_are_not_local() {
        let listed = |address: &str, prefix, up, point_to_point| Listed {
            subnet: Subnet {
                address: address.parse().unwrap(),
                prefix,
            },
            up,
            point_to_point,
        };
        let local = local_subnets([
            // Loopback and the household's network, of both families.
            listed("127.0.0.1", 8, true, false),
            listed("::1", 128, true, false),
            listed("192.0.2.10", 24, true, false),
            listed("2001:db8:1:2::10", 64, true, false),
            listed("fe80::10", 64, true, false),
            // An interface that is down.
            listed("198.51.100.10", 24, false, false),
            // A VPN or a tailnet, which leads to one other end: its network is others'.
            listed("100.101.102.103", 10, true, true),
            listed("fd12:3456:789a::1", 48, true, true),
            // A tunnel with the netmask 0.0.0.0, which would make the whole internet local.
            listed("203.0.113.5", 0, true, true),
            // Networks larger than a household's, on an interface that looks like any other.
            listed("10.1.2.3", 7, true, false),
            listed("2001:db8::10", 32, true, false),
        ]);
        let networks: Vec<String> = local.iter().map(ToString::to_string).collect();
        assert_eq!(
            networks,
            [
                "127.0.0.0/8",
                "::1/128",
                "192.0.2.0/24",
                "2001:db8:1:2::/64",
                "fe80::/64"
            ]
        );
        let network = Network::Fixed(local);
        for from in [
            "100.101.102.104",
            "203.0.113.9",
            "10.0.0.1",
            "2001:db8:9::1",
        ] {
            assert!(!network.reaches(from.parse().unwrap()), "{from}");
        }
        assert!(network.reaches("192.0.2.99".parse().unwrap()));
        // The log names the networks besides loopback and links.
        assert_eq!(network.local(), ["192.0.2.0/24", "2001:db8:1:2::/64"]);
    }

    #[test]
    fn a_sender_is_this_machine_a_link_or_on_a_network_of_an_interface() {
        let network = Network::Fixed(vec![
            Subnet {
                address: "192.0.2.10".parse().unwrap(),
                prefix: 24,
            },
            Subnet {
                address: "2001:db8:1:2::10".parse().unwrap(),
                prefix: 64,
            },
        ]);
        for from in [
            "127.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "169.254.7.7",
            "fe80::7",
            "192.0.2.77",
            "::ffff:192.0.2.77",
            "2001:db8:1:2::77",
        ] {
            assert!(network.reaches(from.parse().unwrap()), "{from}");
        }
        // Another network, private ranges included: it is not one of this machine's.
        for from in [
            "192.0.3.1",
            "198.51.100.7",
            "10.0.0.1",
            "2001:db8:1:3::77",
            "fd00::1",
        ] {
            assert!(!network.reaches(from.parse().unwrap()), "{from}");
        }
        assert!(network.own("192.0.2.10".parse().unwrap()));
        assert!(!network.own("192.0.2.11".parse().unwrap()));
    }

    #[test]
    fn the_session_cookie_is_found_among_others_and_set_as_a_browser_keeps_it_safe() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_static("theme=dark; jukelet-session=abc123 ; other=1"),
        );
        assert_eq!(cookie(&headers).as_deref(), Some("abc123"));
        headers.insert(COOKIE, HeaderValue::from_static("jukelet-session-old=1"));
        assert_eq!(cookie(&headers), None);
        assert_eq!(
            session_cookie("abc123", false),
            "jukelet-session=abc123; HttpOnly; SameSite=Strict; Path=/; Max-Age=2592000"
        );
        assert!(session_cookie("abc123", true).ends_with("; Secure"));
        assert_eq!(
            no_session_cookie(false),
            "jukelet-session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"
        );
        // The browser's cookie is found beside the session's, and sent with the sign-in only.
        headers.insert(
            COOKIE,
            HeaderValue::from_static("jukelet-session=abc123; jukelet-device=def456"),
        );
        assert_eq!(device_cookie_of(&headers).as_deref(), Some("def456"));
        assert_eq!(
            device_cookie("def456", false),
            "jukelet-device=def456; HttpOnly; SameSite=Strict; Path=/api/v1/commands/session.sign-in; \
             Max-Age=31536000"
        );
        assert!(device_cookie("def456", true).ends_with("; Secure"));
    }

    #[test]
    fn every_header_a_proxy_adds_is_refused() {
        for name in [
            "forwarded",
            "x-forwarded-for",
            "x-forwarded",
            "forwarded-for",
            "x-forwarded-host",
            "via",
            "x-real-ip",
            "fastly-client-ip",
            "x-original-forwarded-for",
            "cf-connecting-ip",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(
                axum::http::HeaderName::from_static(name),
                HeaderValue::from_static("192.0.2.1"),
            );
            assert!(forwarded(&headers), "{name}");
        }
        assert!(!forwarded(&HeaderMap::new()));
    }

    #[test]
    fn failed_tries_make_the_next_wait_longer_and_longer() {
        let mut throttle = Throttle::default();
        let start = Instant::now();
        let ada = [
            Tried::Name("ada".into()),
            Tried::sender("192.0.2.4".parse().unwrap()),
        ];
        for _ in 0..FREE {
            assert_eq!(throttle.wait(&ada, start), None);
            throttle.failed(&ada, start, true);
        }
        // The first failures cost nothing; the next waits a second, then two, then four.
        assert_eq!(throttle.wait(&ada, start), None);
        throttle.failed(&ada, start, true);
        assert_eq!(throttle.wait(&ada, start), Some(Duration::from_secs(1)));
        let later = start + Duration::from_secs(1);
        assert_eq!(throttle.wait(&ada, later), None);
        throttle.failed(&ada, later, true);
        assert_eq!(throttle.wait(&ada, later), Some(Duration::from_secs(2)));
        // The same name from elsewhere waits too, and the same sender for another name.
        let elsewhere = [
            Tried::Name("ada".into()),
            Tried::sender("198.51.100.9".parse().unwrap()),
        ];
        assert_eq!(
            throttle.wait(&elsewhere, later),
            Some(Duration::from_secs(2))
        );
        let bob = [
            Tried::Name("bob".into()),
            Tried::sender("192.0.2.4".parse().unwrap()),
        ];
        assert_eq!(throttle.wait(&bob, later), Some(Duration::from_secs(2)));
        // Many failures wait no longer than the longest.
        for _ in 0..40 {
            throttle.failed(&ada, later, true);
        }
        assert_eq!(throttle.wait(&ada, later), Some(LONGEST));
        // A name that signs in is forgotten; its sender is not.
        throttle.succeeded(&Tried::Name("ada".into()));
        assert_eq!(throttle.wait(&[Tried::Name("ada".into())], later), None);
        assert_eq!(throttle.wait(&bob, later), Some(LONGEST));
        // One try of a name or a sender is checked at a time.
        let cat = [
            Tried::Name("cat".into()),
            Tried::sender("198.51.100.20".parse().unwrap()),
        ];
        assert_eq!(throttle.begin(&cat, later), Ok(()));
        assert_eq!(throttle.begin(&cat[..1], later), Err(Busy::Checking));
        assert_eq!(throttle.begin(&cat[1..], later), Err(Busy::Checking));
        throttle.end(&cat);
        assert_eq!(throttle.begin(&cat[1..], later), Ok(()));
        throttle.end(&cat[1..]);
        assert_eq!(throttle.begin(&bob, later), Err(Busy::Wait(LONGEST)));
        // An hour after the last failure, everything is forgotten.
        assert_eq!(throttle.wait(&bob, later + FORGOTTEN), None);
        // A sender is counted by its address: one of IPv6 as well, and an IPv4 address written as one of IPv6 as itself.
        assert_eq!(
            Tried::sender("::ffff:192.0.2.4".parse().unwrap()),
            Tried::sender("192.0.2.4".parse().unwrap())
        );
    }

    #[test]
    fn senders_that_fill_the_throttle_do_not_clear_a_users_wait() {
        let mut throttle = Throttle::default();
        let now = Instant::now();
        let ada = [
            Tried::Name("ada".into()),
            Tried::sender("192.0.2.4".parse().unwrap()),
        ];
        let browser = [Tried::Device("a made-up hash".into())];
        for _ in 0..=FREE {
            throttle.failed(&ada, now, true);
            throttle.failed(&browser, now, true);
        }
        let waits =
            |throttle: &mut Throttle| (throttle.wait(&ada[..1], now), throttle.wait(&browser, now));
        let waiting = Some(Duration::from_secs(1));
        assert_eq!(waits(&mut throttle), (waiting, waiting));
        // Later, more senders than are counted each fail for a name that is no user's, as an IPv6 host can with an
        // address of its network for each try.
        let later = now + Duration::from_millis(10);
        for each in 0..COUNTED + 10 {
            let from = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 2, 0, 0, 0, each as u16));
            let tried = [Tried::Name(format!("x{each}")), Tried::sender(from)];
            throttle.failed(&tried, later, false);
        }
        assert_eq!(waits(&mut throttle), (waiting, waiting));
        // Senders and names that are no user's are counted only up to the cap of each, which the oldest left, Ada's
        // sender among them; the name of a user is kept besides.
        let senders = (throttle.failures.keys()).filter(|tried| matches!(tried, Tried::Sender(_)));
        let names = (throttle.failures.keys()).filter(|tried| matches!(tried, Tried::Name(_)));
        assert_eq!((senders.count(), names.count()), (COUNTED, COUNTED + 1));
    }

    #[test]
    fn two_senders_of_one_ipv6_network_are_counted_apart() {
        let mut throttle = Throttle::default();
        let now = Instant::now();
        let phone = [Tried::sender("2001:db8:1:2::1".parse().unwrap())];
        let tablet = [Tried::sender("2001:db8:1:2:ffff::9".parse().unwrap())];
        for _ in 0..=FREE {
            throttle.failed(&phone, now, false);
        }
        assert_eq!(throttle.wait(&phone, now), Some(Duration::from_secs(1)));
        assert_eq!(throttle.wait(&tablet, now), None);
        let link = [Tried::sender("fe80::1".parse().unwrap())];
        let other_link = [Tried::sender("fe80::2".parse().unwrap())];
        throttle.failed(&link, now, false);
        assert_ne!(link, other_link);
        assert_eq!(throttle.wait(&other_link, now), None);
    }

    #[test]
    fn tokens_are_judged_by_the_time_the_node_tells_not_by_the_system_s_clock() {
        let clock = AccessClock::system();
        // Before the node told any time, the system's.
        let system = system_now();
        assert!(clock.token_now().abs_diff(system) <= 1);
        // A node whose time stands years before the system's clock, as when that clock jumped ahead.
        clock.tell(crate::users::TokenTime::uncertain(1_000_000_000));
        assert!(clock.token_now() <= 1_000_000_001);
        // The throttle and the sessions go on by the system's clock.
        assert!(clock.unix().abs_diff(system) <= 1);
        // A clock a test holds judges tokens by its own time.
        let held = AccessClock::held(Some(1_000));
        held.tell(crate::users::TokenTime::trusted(5_000));
        assert_eq!(held.token_now(), 1_000);
    }
}
