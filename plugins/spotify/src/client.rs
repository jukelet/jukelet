//! The plugin's client of the service for one account: it finishes a sign-in, keeps the account's tokens fresh, and
//! asks the Web API with them (row B2 of the plan of 0.4; R-01).
//!
//! What the service's answers mean here:
//!
//! - 401 from the Web API: the access token is not taken. The client renews it once and asks again. A second 401
//!   ends nothing: the token endpoint has just taken the refresh token, so the sign-in holds. The Web API is then
//!   not asked for the account for a minute, for playback neither, since each try would cost a renewal; this has
//!   a failure of its own ([`Failure::TokenRefused`]), which a host hears as a service that cannot be reached.
//! - 400 `invalid_grant` from the token endpoint: the refresh token has ended, six months after the sign-in, or was
//!   taken back. Only this ends a sign-in: the tokens are forgotten, and the account needs a new one.
//! - 429, from the Web API or the token endpoint: too many requests. With `"reason": "QUOTA_EXCEEDED"` in its body
//!   it is the quota of the developer account the app belongs to, otherwise the rate limit of the app. Either way
//!   no client of the app ([`Limits`]) asks anything more until the time the answer names has passed. The one
//!   request made within a wait is the change of a code for tokens, since a code holds for minutes only.
//! - 403: the service refuses the account: it is neither the app's owner nor on the list of the app's users, or the
//!   app's owner has no Premium subscription. The service's documents do not tell the two apart.
//! - 5xx: the service is not well. It is said as a service that cannot be reached, which is asked again later.
//!
//! Tokens the service has given are never lost to a store that fails: the client keeps them in its memory, goes on
//! with them, and tries the store again each time it is asked something ([`Client::not_kept`]).

use crate::http::{Exchange, Method, Request, Response, form, sentence, word};
use crate::limits::{Limits, Promise, Urgency, WAIT_UNSAID, Wait};
use crate::sign_in::{App, Hosts, NotACode, Pending};
use crate::tokens::{Kept, Standing, TokenStore};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The time, in seconds since 1970, as the host's time service has it.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// Whether the clock is to be trusted now: whether the system says it is synchronised.
pub type Sure = Arc<dyn Fn() -> bool + Send + Sync>;

/// How long before its end an access token is renewed, so that a request sent with it arrives while it holds.
pub const RENEW_BEFORE: u64 = 60;

/// How long an access token is taken to hold when the token endpoint does not say: the hour the service's
/// documents name. A token that ends sooner is refused with 401 and renewed then.
pub const ACCESS_HOLDS: u64 = 3600;

/// The shortest time an access token is taken to hold, whatever the token endpoint says: twice [`RENEW_BEFORE`],
/// so that a token is never due for renewal at the moment it is given and each request asks for another.
pub const ACCESS_HOLDS_AT_LEAST: u64 = 2 * RENEW_BEFORE;

/// Why an account needs a sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// No tokens are kept for it.
    NeverSignedIn,
    /// The service refused the refresh token on or after the day the sign-in was taken to end.
    RanOut,
    /// The service refused the refresh token before that day: the listener took the app's access back, or the app
    /// changed.
    TakenBack,
    /// The service refused the refresh token, and the day the sign-in was to end is not known: it ran out, or it
    /// was taken back.
    Ended,
    /// What is kept for it cannot be read as tokens: it was cut short, or written by a version that keeps them
    /// otherwise. It stays where it is until a sign-in replaces it.
    Unreadable,
}

/// Why the client could not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The account needs a sign-in (F-SRC-9).
    SignInNeeded(Why),
    /// What the listener pasted gives no code.
    NotACode(NotACode),
    /// The service did not take the code: it was used before, is older than a few minutes, or is of another
    /// sign-in. The sign-in is started again.
    CodeRefused,
    /// The service refuses the account (403), in its words.
    NotAllowed(String),
    /// Too many requests of the app, as the service said; what was asked is not asked for this many seconds.
    RateLimited { seconds: u32 },
    /// The plugin's own count of requests (D176) has no room for one of this urgency for this many seconds: it was
    /// not sent, and the service asked for no wait. Said to the host as `timeout`, never as `rate-limited`, so that
    /// the host does not take the plugin's own pacing for its service's and hold back the whole source.
    Held { seconds: u32 },
    /// The quota of the developer account is used up; nothing is asked for this many seconds.
    QuotaExceeded { seconds: u32 },
    /// The service could not be reached, in the host's words, or answered that it is not well (5xx).
    Unreachable(String),
    /// The Web API refuses (401) an access token the token endpoint has just given, in its words. The sign-in
    /// holds, since the refresh token was taken, and a new one would not help; nothing is asked of the Web API
    /// for the account for this many seconds, playback neither, since each try would cost a renewal.
    TokenRefused { seconds: u32, said: String },
    /// An answer the client does not know, by its status and the service's word for it, if it gave one.
    Unexpected { status: u16, said: String },
    /// The store of the tokens could not be asked, in its words.
    Store(String),
    /// Another sign-in was begun for the account, or it was signed out, while the service was asked: the tokens
    /// this sign-in got are not kept.
    Superseded,
}

impl From<Wait> for Failure {
    fn from(wait: Wait) -> Self {
        match wait.quota {
            true => Failure::QuotaExceeded {
                seconds: wait.seconds,
            },
            false => Failure::RateLimited {
                seconds: wait.seconds,
            },
        }
    }
}

impl From<Failure> for jukelet_plugin_api::types::Error {
    fn from(failure: Failure) -> Self {
        use jukelet_plugin_api::types::Error;
        match failure {
            Failure::SignInNeeded(_) => Error::AuthorisationNeeded,
            Failure::RateLimited { seconds } | Failure::QuotaExceeded { seconds } => {
                Error::RateLimited(seconds)
            }
            // Not now: the question is asked when the count has room, and the host asks again meanwhile.
            Failure::Held { .. } => Error::Timeout,
            Failure::Unreachable(said) => Error::Unreachable(said),
            // The service does not serve the account for now, and nothing the household does would change
            // that: the host tries again later, as when the service is not well, and asks for no sign-in.
            Failure::TokenRefused { said, .. } => Error::Unreachable(format!(
                "the service refuses a token it has just given: {said}"
            )),
            Failure::NotAllowed(said) => {
                Error::Other(format!("the service refuses the account: {said}"))
            }
            Failure::NotACode(_) | Failure::CodeRefused | Failure::Superseded => {
                Error::Other("the sign-in was not finished".into())
            }
            Failure::Unexpected { status, said } => {
                Error::Other(format!("the service answered {status} {said}"))
            }
            // Without the store's words, which may name where on the node it keeps things.
            Failure::Store(_) => Error::Other(
                "what is kept of the account's sign-in could not be read or kept".into(),
            ),
        }
    }
}

/// The account that signed in, as the service names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    /// The account's identifier that never changes, by which two accounts are told apart. An answer without it
    /// gives the older `id` here.
    pub account: String,
    /// The name the account shows, if it has one.
    pub name: Option<String>,
    /// The identifier the service names the account's user by where it says who owns a playlist, if it gave one.
    pub user: Option<String>,
}

/// A sign-in that was finished: the service gave tokens, and the account is signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    /// Who signed in, or why the service did not say yet: it could not be reached, or asked to wait. The account
    /// is signed in all the same, and [`Client::me`] asks again.
    pub who: Result<Me, Failure>,
    /// Why the tokens are in the node's memory only, as [`Client::not_kept`] says it, when the store did not take
    /// them: the sign-in then ends with the program unless a later try keeps them.
    pub not_kept: Option<String>,
}

/// Why the tokens are in the node's memory only when the store did not take them.
pub const NOT_TAKEN: &str = "the place where the node keeps sign-ins did not take it";

/// What the token endpoint gave.
struct Granted {
    access: String,
    /// For how many seconds the access token holds.
    holds: u64,
    refresh: Option<String>,
    scope: Option<String>,
}

impl Granted {
    /// Reads the answer leniently: an answer with tokens is taken whatever else it holds and however it writes the
    /// time, since an answer that cannot be read loses a refresh token the service has already replaced.
    fn read(body: &[u8]) -> Option<Self> {
        let body: serde_json::Value = serde_json::from_slice(body).ok()?;
        let text = |name: &str| {
            (body.get(name).and_then(|value| value.as_str()))
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let seconds = |seconds: f64| {
            (seconds.is_finite() && seconds >= 0.0).then(|| {
                // Whole seconds of a time that is in measure; a longer one is as good as the longest.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let whole = seconds.min(4_000_000_000.0) as u64;
                whole
            })
        };
        let holds = match body.get("expires_in") {
            Some(serde_json::Value::Number(number)) => number.as_f64().and_then(seconds),
            Some(serde_json::Value::String(text)) => {
                text.trim().parse::<f64>().ok().and_then(seconds)
            }
            _ => None,
        };
        Some(Self {
            access: text("access_token")?,
            holds: holds.unwrap_or(ACCESS_HOLDS).max(ACCESS_HOLDS_AT_LEAST),
            refresh: text("refresh_token"),
            scope: text("scope"),
        })
    }
}

/// What tokens that are kept are of.
#[derive(Debug, Clone, Copy)]
enum Tokens {
    /// A sign-in that was just finished, with the number the client began it under, if it began it.
    SignIn(Option<u64>),
    /// A renewal that began under this generation.
    Renewed(u64),
}

/// What the handles of one client share.
struct State {
    store: Box<dyn TokenStore + Send>,
    /// Tokens the store did not take, with its words: they are used from here and offered to the store again.
    unsaved: Option<(Kept, String)>,
    /// The sign-in ended and the store could not forget its tokens: they are taken as forgotten, and the store
    /// is asked to forget them again each time the client is asked something.
    ended: bool,
    /// Until when the Web API is not asked for this account, and what it said: it refused a token the token
    /// endpoint had just given, and asking again would cost a renewal each time.
    refused: Option<(u64, String)>,
    /// The number of the sign-in begun last with [`Client::begin`]; 0 before any.
    sign_in: u64,
}

/// The client of one account. A clone is another handle of the same client: the source's worker asks with one
/// while a sign-in is finished with another, and neither waits for a request of the other.
#[derive(Clone)]
pub struct Client {
    app: App,
    hosts: Hosts,
    /// The key the configuration gives the account, under which its tokens are kept.
    account: String,
    exchange: Exchange,
    clock: Clock,
    /// Whether the clock is to be trusted now.
    sure: Sure,
    /// What the clients of the app's accounts share.
    limits: Limits,
    state: Arc<Mutex<State>>,
    /// Held while a token is renewed, so that two handles do not spend the same refresh token.
    renewing: Arc<Mutex<()>>,
    /// Counts the times the account behind the client may have changed: a sign-in, and tokens forgotten.
    generation: Arc<AtomicU64>,
    /// The accepted command whose requests this handle sends, whose promise they are counted in.
    promise: Option<Promise>,
}

impl core::fmt::Debug for Client {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Client {{ account: {:?}, .. }}", self.account)
    }
}

impl Client {
    /// The client of the account kept under `account`. Every client of one app is given the same `limits`.
    ///
    /// There is one client for an account, and further handles of it are its clones: two clients made for the
    /// same account would each renew with the refresh token the other has just spent.
    pub fn new(
        app: App,
        hosts: Hosts,
        account: &str,
        exchange: Exchange,
        clock: Clock,
        store: Box<dyn TokenStore + Send>,
        limits: Limits,
    ) -> Self {
        Self {
            app,
            hosts,
            account: account.to_owned(),
            exchange,
            clock,
            sure: Arc::new(|| true),
            limits,
            state: Arc::new(Mutex::new(State {
                store,
                unsaved: None,
                ended: false,
                refused: None,
                sign_in: 0,
            })),
            renewing: Arc::default(),
            generation: Arc::default(),
            promise: None,
        }
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    /// The client's state, which is never held while a request is under way.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A number that changes whenever the account behind the client may have: with a sign-in, and when its tokens
    /// are forgotten. What was learnt of the account under another number is not true of it any more.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// The tokens of the account: those the store did not take yet, or those it holds.
    fn read(&self) -> Result<Option<Kept>, Failure> {
        let state = self.state();
        if state.ended {
            return Ok(None);
        }
        if let Some((kept, _)) = &state.unsaved {
            return Ok(Some(kept.clone()));
        }
        match state.store.load(&self.account).map_err(Failure::Store)? {
            Some(text) => match Kept::from_text(&text) {
                // Tokens of another app, as after the `client-id` of the source was changed, are not a sign-in
                // here: the account is not signed in, and the service is not asked with them. They stay where
                // they are until a sign-in replaces them or the account is signed out.
                Ok(kept) => Ok(Some(kept).filter(|kept| {
                    (kept.app.as_deref()).is_none_or(|app| app == self.app.client_id)
                })),
                Err(_) => Err(Failure::SignInNeeded(Why::Unreadable)),
            },
            None => Ok(None),
        }
    }

    /// The tokens of the account, after offering the store what it did not take: tokens to keep, or the
    /// forgetting of tokens that ended.
    fn kept(&mut self) -> Result<Option<Kept>, Failure> {
        let mut state = self.state();
        if state.ended && state.store.clear(&self.account).is_ok() {
            state.ended = false;
        }
        if let Some((kept, _)) = state.unsaved.clone() {
            state.unsaved = match state.store.save(&self.account, &kept.to_text()) {
                Ok(()) => None,
                Err(said) => Some((kept, said)),
            };
        }
        drop(state);
        self.read()
    }

    /// Gives the tokens to the store. If it does not take them they stay in the client's memory, so that tokens
    /// the service gave, a refresh token that replaced the one before among them, are not lost with the failure.
    ///
    /// `of` says what the tokens are of: a sign-in, after which the account may be another, or a renewal begun
    /// under a generation. Renewed tokens are dropped, and false is the answer, if the generation is another
    /// by now: someone signed in or out while the token endpoint was asked, and that is not undone. The tokens
    /// of a sign-in are dropped likewise if another was begun since.
    fn keep(&mut self, kept: &Kept, of: Tokens) -> bool {
        let mut state = self.state();
        // The generation changes and is compared with the state held, so that who reads the generation and
        // then the tokens never has the tokens of the account before under the new number.
        match of {
            Tokens::SignIn(Some(number)) if number != state.sign_in => return false,
            Tokens::SignIn(_) => {
                self.generation.fetch_add(1, Ordering::SeqCst);
            }
            Tokens::Renewed(generation) if generation != self.generation() => return false,
            Tokens::Renewed(_) => {}
        }
        state.ended = false;
        state.refused = None;
        state.unsaved = match state.store.save(&self.account, &kept.to_text()) {
            Ok(()) => None,
            Err(said) => Some((kept.clone(), said)),
        };
        true
    }

    /// Why the account's tokens would not outlive the program, in words for the household: the store did not
    /// take them when it was last offered them, or it keeps nothing beyond the program, in its own words for that.
    /// What the store said when it failed stays behind: it may name where on the node it keeps things, and the
    /// host shows this to whoever asks for the accounts' notices.
    pub fn not_kept(&self) -> Option<String> {
        let state = self.state();
        match &state.unsaved {
            Some(_) => Some(NOT_TAKEN.into()),
            None => state.store.ends_with_the_program(),
        }
    }

    /// Begins a sign-in at the client's app, with random bytes of the host's for the proof key and the state the host
    /// gave the sign-in. It is finished with [`finish`](Self::finish), and takes the place of one begun before: what
    /// the service gives for an earlier one from now on is not kept, even if it was being asked already.
    pub fn begin(&self, verifier: &[u8; crate::pkce::VERIFIER_BYTES], state: &str) -> Pending {
        let mut pending = crate::sign_in::begin(&self.app, &self.hosts, verifier, state);
        let mut state = self.state();
        state.sign_in += 1;
        pending.number = Some(state.sign_in);
        pending
    }

    /// The client with a way to ask whether its clock is to be trusted. A sign-in made while it is not is kept
    /// without a day it ends on ([`Kept::ends`]). Without this the clock is always trusted.
    #[must_use]
    pub fn sure_when(mut self, sure: Sure) -> Self {
        self.sure = sure;
        self
    }

    /// When the account's sign-in is taken to end, in seconds since 1970; none when it is not signed in, what is
    /// kept cannot be read, or the day is not known.
    pub fn ends(&self) -> Option<u64> {
        self.read().ok().flatten().and_then(|kept| kept.ends())
    }

    /// Whether what is kept under the account's key is the tokens of another app than the client's, as after the
    /// `client-id` of the source was changed: they are not a sign-in here, and stay until a sign-in replaces them
    /// or the account is signed out.
    pub fn keeps_another_apps(&self) -> bool {
        let state = self.state();
        (state.store.load(&self.account).ok().flatten())
            .and_then(|text| Kept::from_text(&text).ok())
            .and_then(|kept| kept.app)
            .is_some_and(|app| app != self.app.client_id)
    }

    /// Why the day the account's sign-in ends is not known, if the account is signed in and it is not.
    pub fn day_unsure(&self) -> Option<String> {
        (self.read().ok().flatten())
            .filter(|kept| kept.day_unsure)
            .map(|_| {
                "the node's clock was not synchronised when the account signed in; signing in again with a \
                 synchronised clock gives the day"
                    .into()
            })
    }

    /// How the account's sign-in stands now; none when it is not signed in.
    pub fn standing(&self) -> Result<Option<Standing>, Failure> {
        Ok(self.read()?.map(|kept| kept.standing(self.now())))
    }

    /// Signs the account out on the node: its tokens are forgotten. The service keeps the listener's agreement,
    /// which the listener takes back in their account's settings.
    ///
    /// If the store cannot forget them, that is the failure, and the tokens are forgotten all the same: the
    /// client takes them as gone, and asks the store again whenever it is asked something.
    pub fn forget(&mut self) -> Result<(), Failure> {
        self.forget_of(None).unwrap_or(Ok(()))
    }

    /// Forgets the tokens; with a generation, only if it is still that one, and none is the answer if it is not.
    fn forget_of(&mut self, generation: Option<u64>) -> Option<Result<(), Failure>> {
        let mut state = self.state();
        if generation.is_some_and(|generation| generation != self.generation()) {
            return None;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        // A sign-out ends a sign-in that is under way as well: what the service gives for it is not kept.
        if generation.is_none() {
            state.sign_in += 1;
        }
        state.unsaved = None;
        state.refused = None;
        let cleared = state.store.clear(&self.account);
        state.ended = cleared.is_err();
        Some(cleared.map_err(Failure::Store))
    }

    fn send(&self, request: &Request) -> Result<Response, Failure> {
        (self.exchange)(request).map_err(Failure::Unreachable)
    }

    /// What a 429 means: the wait it asks for is taken for the whole app, and given as the failure.
    fn limited(&self, response: &Response) -> Failure {
        let quota = said(response).reason.as_deref() == Some("QUOTA_EXCEEDED");
        (self.limits)
            .wait(self.now(), response.header("retry-after"), quota)
            .into()
    }

    /// Asks the token endpoint. `Ok(Err(word))` is its refusal by the word it gave (`invalid_grant`). The request
    /// is counted with the app's, and never held back by the count: a code holds for minutes, and a token that
    /// ended is of no use.
    fn token(&self, fields: &[(&str, &str)]) -> Result<Result<Granted, String>, Failure> {
        self.limits.count(self.now());
        let response = self.send(&Request {
            method: Method::Post,
            url: format!("{}/api/token", self.hosts.accounts),
            headers: vec![(
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            )],
            body: Some(form(fields)),
        })?;
        let refusal = || {
            let body: serde_json::Value =
                serde_json::from_slice(&response.body).unwrap_or(serde_json::Value::Null);
            (body.get("error").and_then(|error| error.as_str())).map(word)
        };
        match response.status {
            200 => Granted::read(&response.body)
                .map(Ok)
                .ok_or(Failure::Unexpected {
                    status: 200,
                    said: "without tokens".into(),
                }),
            429 => Err(self.limited(&response)),
            status @ 500..=599 => Err(unwell(status)),
            400 => match refusal() {
                Some(refused) => Ok(Err(refused)),
                None => Err(Failure::Unexpected {
                    status: 400,
                    said: String::new(),
                }),
            },
            status => Err(Failure::Unexpected {
                status,
                said: refusal().unwrap_or_default(),
            }),
        }
    }

    /// Finishes a sign-in with what the listener pasted: takes the code out of it, changes it for tokens with the
    /// proof key, keeps them with the time as the day of the sign-in, and asks the service who signed in, which
    /// also shows whether it lets the account use the app.
    ///
    /// Once the service has given tokens the code is spent and the account is signed in, so whatever happens
    /// after that is said inside [`SignedIn`] and not as a failure of the sign-in. The two answers that are a
    /// failure all the same: the service refuses the account (403; the tokens stay, for the day the household puts
    /// the account on the app's list), or takes the tokens back at once.
    pub fn finish(&mut self, pending: &Pending, pasted: &str) -> Result<SignedIn, Failure> {
        let code = pending.code(pasted).map_err(Failure::NotACode)?;
        let now = self.now();
        let granted = self.token(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &pending.redirect),
            ("client_id", &self.app.client_id),
            ("code_verifier", &pending.verifier),
        ])?;
        let granted = match granted {
            Ok(granted) => granted,
            Err(refused) if refused == "invalid_grant" => return Err(Failure::CodeRefused),
            Err(refused) => {
                return Err(Failure::Unexpected {
                    status: 400,
                    said: refused,
                });
            }
        };
        let Some(refresh) = granted.refresh else {
            return Err(Failure::Unexpected {
                status: 200,
                said: "without a refresh token".into(),
            });
        };
        // The account may be another than the one that was signed in before.
        let kept = self.keep(
            &Kept {
                access: granted.access,
                access_until: now.saturating_add(granted.holds),
                refresh,
                signed_in: now,
                scope: granted.scope.unwrap_or_default(),
                day_unsure: !(self.sure)(),
                app: Some(self.app.client_id.clone()),
            },
            Tokens::SignIn(pending.number),
        );
        if !kept {
            return Err(Failure::Superseded);
        }
        let who = match self.me() {
            Err(failure @ (Failure::NotAllowed(_) | Failure::SignInNeeded(_))) => {
                return Err(failure);
            }
            who => who,
        };
        Ok(SignedIn {
            who,
            not_kept: self.not_kept(),
        })
    }

    /// Gets a new access token with the refresh token, and keeps the new refresh token if the service gives one.
    /// One handle renews at a time; one that waited takes the tokens the other got.
    fn renew(&mut self, kept: &Kept) -> Result<Kept, Failure> {
        let renewing = self.renewing.clone();
        let _renewing = renewing.lock().unwrap_or_else(PoisonError::into_inner);
        match self.read()? {
            Some(now_kept) if now_kept.access != kept.access => return Ok(now_kept),
            Some(_) => {}
            None => return Err(Failure::SignInNeeded(Why::NeverSignedIn)),
        }
        // A sign-in or a sign-out does not wait for a renewal. If one happens while the token endpoint is
        // asked, what comes back is of the sign-in before, and is neither kept nor taken as its end.
        let generation = self.generation();
        let instead = |client: &Self| match client.read()? {
            Some(kept) => Ok(kept),
            None => Err(Failure::SignInNeeded(Why::NeverSignedIn)),
        };
        let now = self.now();
        let granted = self.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &kept.refresh),
            ("client_id", &self.app.client_id),
        ])?;
        match granted {
            Ok(granted) => {
                let renewed = Kept {
                    access: granted.access,
                    access_until: now.saturating_add(granted.holds),
                    refresh: granted.refresh.unwrap_or_else(|| kept.refresh.clone()),
                    signed_in: kept.signed_in,
                    scope: granted.scope.unwrap_or_else(|| kept.scope.clone()),
                    day_unsure: kept.day_unsure,
                    // The service renewed them for this app: tokens kept before the app was recorded are its
                    // own from here on.
                    app: Some(self.app.client_id.clone()),
                };
                match self.keep(&renewed, Tokens::Renewed(generation)) {
                    true => Ok(renewed),
                    false => instead(self),
                }
            }
            Err(refused) if refused == "invalid_grant" => {
                let why = match kept.standing(now) {
                    Standing::Due => Why::RanOut,
                    Standing::Holds { .. } | Standing::EndsSoon { .. } => Why::TakenBack,
                    Standing::DayUnknown => Why::Ended,
                };
                // The sign-in ended whether or not the store can forget its tokens: the client takes them as
                // gone and asks the store again later, so the dead refresh token is not sent a second time.
                match self.forget_of(Some(generation)) {
                    Some(_) => Err(Failure::SignInNeeded(why)),
                    None => instead(self),
                }
            }
            Err(refused) => Err(Failure::Unexpected {
                status: 400,
                said: refused,
            }),
        }
    }

    /// The clock the client was given.
    pub fn clock(&self) -> Clock {
        self.clock.clone()
    }

    /// Asks the Web API with GET for a path under `/v1`, as `/me`, and gives the JSON of its answer. What the
    /// request is for decides whether it is sent while the app's count of requests is high ([`Limits::admit`]).
    pub fn get(&mut self, urgency: Urgency, path: &str) -> Result<serde_json::Value, Failure> {
        let response = self.answered(urgency, Method::Get, path, None)?;
        serde_json::from_slice(&response.body).map_err(|_| Failure::Unexpected {
            status: 200,
            said: "with a body that is not JSON".into(),
        })
    }

    /// Asks the Web API to change something, as `PUT` or `DELETE` on a path under `/v1`, and gives nothing but
    /// whether it did: the body of its answer is not read.
    pub fn change(&mut self, urgency: Urgency, method: Method, path: &str) -> Result<(), Failure> {
        self.answered(urgency, method, path, None).map(|_| ())
    }

    /// Asks the Web API about the account's player or has it do something, with the urgency of what it is asked
    /// for: `GET` gives the JSON of the answer, or none when the answer has no body, as the player answers 204
    /// while it plays nothing; a command, `PUT` or `POST` with an optional JSON body, gives none, whatever its
    /// answer holds.
    pub fn player(
        &mut self,
        urgency: Urgency,
        method: Method,
        path: &str,
        body: Option<&str>,
    ) -> Result<Option<serde_json::Value>, Failure> {
        let response = self.answered(urgency, method, path, body)?;
        if method != Method::Get || response.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        serde_json::from_slice(&response.body)
            .map(Some)
            .map_err(|_| Failure::Unexpected {
                status: response.status,
                said: "with a body that is not JSON".into(),
            })
    }

    /// The ceilings the app's requests are counted under.
    pub fn budget(&self) -> crate::limits::Budget {
        self.limits.budget()
    }

    /// Accepts a listener's command that sends at most `requests`, or refuses it with the failure it would meet
    /// first: a wait the service asked for, a token the Web API refused, or the plugin's own count ([`Limits`]),
    /// which is [`Failure::Held`] as everywhere. The requests are promised to the command in the count, and are then
    /// sent whatever the count ([`Urgency::Command`]). A host that must answer at once whether a command will be
    /// tried asks this.
    pub fn accept(&self, requests: u32, output: &std::sync::Arc<()>) -> Result<Promise, Failure> {
        if let Some(wait) = self.limits.waiting(self.now()) {
            return Err(wait.into());
        }
        if let Some(refused) = self.refused() {
            return Err(refused);
        }
        (self.limits.accept(self.now(), requests, output))
            .map_err(|seconds| Failure::Held { seconds })
    }

    /// Counts the commands' requests this handle sends from now on in what `promise` was promised, until it is
    /// given another or none.
    pub fn charge(&mut self, promise: Option<Promise>) {
        self.promise = promise;
    }

    /// The count of the app's requests, which every client of the app shares.
    /// The household's app at the service that the client signs in with.
    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Gives up what an accepted command was promised and did not send: it is over.
    pub fn settle(&self, promise: Promise) {
        self.limits.settle(promise);
    }

    /// Counts the app's requests as an output `spotify-connect` needs while `output` is there
    /// ([`Limits::serve_commands`]).
    pub fn serve_commands(&self, output: &std::sync::Arc<()>) {
        self.limits.serve_commands(output);
    }

    /// Asks the Web API and gives its answer if it is one of success; any other is the failure it means.
    fn answered(
        &mut self,
        urgency: Urgency,
        method: Method,
        path: &str,
        body: Option<&str>,
    ) -> Result<Response, Failure> {
        // What costs nothing to look at first: a request that is not to be sent reads no tokens from the store.
        if let Some(wait) = self.limits.waiting(self.now()) {
            return Err(wait.into());
        }
        if let Some(refused) = self.refused() {
            return Err(refused);
        }
        // The requests of a command accepted are sent whatever the count (`Limits::admit`).
        if urgency != Urgency::Command {
            (self.limits.room(self.now(), urgency)).map_err(|seconds| Failure::Held { seconds })?;
        }
        let Some(mut kept) = self.kept()? else {
            return Err(Failure::SignInNeeded(Why::NeverSignedIn));
        };
        if self.now().saturating_add(RENEW_BEFORE) >= kept.access_until {
            kept = self.renew(&kept)?;
        }
        let admit = |client: &Self| match (urgency, client.promise) {
            (Urgency::Command, Some(promise)) => {
                client.limits.spend(client.now(), promise);
                Ok(())
            }
            _ => (client.limits.admit(client.now(), urgency))
                .map_err(|seconds| Failure::Held { seconds }),
        };
        admit(self)?;
        let mut response = self.ask(method, path, body, &kept)?;
        if response.status == 401 {
            kept = self.renew(&kept)?;
            admit(self)?;
            response = self.ask(method, path, body, &kept)?;
        }
        match response.status {
            200..=299 => Ok(response),
            // After a renewal too: the token endpoint took the refresh token a moment ago, so this is no end of
            // the sign-in, and asking a third time would not end. The Web API is left alone for a while, since
            // each further try would cost a renewal.
            401 => {
                let said = said(&response).message;
                let until = self.now().saturating_add(u64::from(WAIT_UNSAID));
                self.state().refused = Some((until, said.clone()));
                Err(Failure::TokenRefused {
                    seconds: WAIT_UNSAID,
                    said,
                })
            }
            429 => Err(self.limited(&response)),
            403 => Err(Failure::NotAllowed(said(&response).message)),
            status @ 500..=599 => Err(unwell(status)),
            status => Err(Failure::Unexpected {
                status,
                said: said(&response).message,
            }),
        }
    }

    /// What the Web API said when it refused a token just given, while it is left alone for that.
    fn refused(&self) -> Option<Failure> {
        let now = self.now();
        let mut state = self.state();
        match &state.refused {
            // A clock that was set back does not lengthen it.
            Some((until, said)) if *until > now && *until - now <= u64::from(WAIT_UNSAID) => {
                Some(Failure::TokenRefused {
                    seconds: u32::try_from(*until - now).unwrap_or(WAIT_UNSAID),
                    said: said.clone(),
                })
            }
            _ => {
                state.refused = None;
                None
            }
        }
    }

    fn ask(
        &self,
        method: Method,
        path: &str,
        body: Option<&str>,
        kept: &Kept,
    ) -> Result<Response, Failure> {
        let mut headers = vec![("Authorization".into(), format!("Bearer {}", kept.access))];
        if body.is_some() {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        self.send(&Request {
            method,
            url: format!("{}/v1{path}", self.hosts.api),
            headers,
            body: body.map(str::to_owned),
        })
    }

    /// Who is signed in: the first question after a sign-in, which every account that may use the app is answered.
    /// It is asked as playback is, since someone waits for a sign-in.
    pub fn me(&mut self) -> Result<Me, Failure> {
        self.who(Urgency::Playback)
    }

    /// Who is signed in, asked with the urgency of what it is asked for.
    pub fn who(&mut self, urgency: Urgency) -> Result<Me, Failure> {
        let answer = self.get(urgency, "/me")?;
        let text = |name: &str| answer.get(name).and_then(|value| value.as_str());
        match text("account_id").or(text("id")) {
            Some(account) => Ok(Me {
                account: account.to_owned(),
                name: text("display_name").map(str::to_owned),
                user: text("id").map(str::to_owned),
            }),
            None => Err(Failure::Unexpected {
                status: 200,
                said: "without the account's identifier".into(),
            }),
        }
    }
}

/// A 5xx: the service is there and not well, which for the one who waits is a service that cannot be reached.
fn unwell(status: u16) -> Failure {
    Failure::Unreachable(format!("the service answered {status}"))
}

/// What a refusal of the Web API says: a `message` and for a quota a `reason`, inside an object `error` or at the
/// top of the body. The service's documents show the fields and not where they stand, so both places are read.
struct Said {
    message: String,
    reason: Option<String>,
}

fn said(response: &Response) -> Said {
    let body: serde_json::Value =
        serde_json::from_slice(&response.body).unwrap_or(serde_json::Value::Null);
    let inner = body.get("error").filter(|error| error.is_object());
    let text = |name: &str| {
        (inner.and_then(|error| error.get(name)))
            .or_else(|| body.get(name))
            .and_then(|value| value.as_str())
            .map(sentence)
    };
    Said {
        message: text("message").unwrap_or_default(),
        reason: text("reason"),
    }
}
