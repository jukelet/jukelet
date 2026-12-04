//! The plugin's client of the service for one account: it finishes a sign-in, keeps the account's tokens fresh, and
//! asks the Web API with them (row B2 of the plan of 0.4; R-01).
//!
//! What the service's answers mean here:
//!
//! - 401 from the Web API: the access token is not taken. The client renews it once and asks again.
//! - 400 `invalid_grant` from the token endpoint: the refresh token has ended, six months after the sign-in, or was
//!   taken back. The tokens are forgotten, and the account needs a sign-in.
//! - 429: too many requests. With `"reason": "QUOTA_EXCEEDED"` in its body it is the quota of the developer account
//!   the app belongs to, otherwise the rate limit of the app. Either way the client asks nothing more of the Web API
//!   until the time the answer names has passed.
//! - 403: the service refuses the account: it is not on the list of the app's users, or the app's owner has no
//!   Premium subscription. The service's documents do not tell the two apart.

use crate::http::{Exchange, Method, Request, Response, form};
use crate::sign_in::{App, Hosts, NotACode, Pending};
use crate::tokens::{Kept, Standing, TokenStore};
use serde::Deserialize;
use std::sync::Arc;

/// The time, in seconds since 1970, as the host's time service has it.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// How long before its end an access token is renewed, so that a request sent with it arrives while it holds.
pub const RENEW_BEFORE: u64 = 60;

/// How long the client waits after a 429 that names no time: the service publishes neither the size of a quota nor
/// when it fills again.
pub const WAIT_UNSAID: u32 = 60;

/// Why an account needs a sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// No tokens are kept for it.
    NeverSignedIn,
    /// The service refused the refresh token on or after the day the sign-in was taken to end.
    RanOut,
    /// The service refused the tokens before that day: the listener took the app's access back, or the app changed.
    TakenBack,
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
    /// Too many requests of the app; nothing is asked for this many seconds.
    RateLimited { seconds: u32 },
    /// The quota of the developer account is used up; nothing is asked for this many seconds.
    QuotaExceeded { seconds: u32 },
    /// The service could not be reached, in the host's words.
    Unreachable(String),
    /// An answer the client does not know, by its status and the service's word for it, if it gave one.
    Unexpected { status: u16, said: String },
    /// The tokens could not be read or kept, in the store's words.
    Store(String),
}

impl From<Failure> for jukelet_plugin_api::types::Error {
    fn from(failure: Failure) -> Self {
        use jukelet_plugin_api::types::Error;
        match failure {
            Failure::SignInNeeded(_) => Error::AuthorisationNeeded,
            Failure::RateLimited { seconds } | Failure::QuotaExceeded { seconds } => {
                Error::RateLimited(seconds)
            }
            Failure::Unreachable(said) => Error::Unreachable(said),
            Failure::NotAllowed(said) => {
                Error::Other(format!("the service refuses the account: {said}"))
            }
            Failure::NotACode(_) | Failure::CodeRefused => {
                Error::Other("the sign-in was not finished".into())
            }
            Failure::Unexpected { status, said } => {
                Error::Other(format!("the service answered {status} {said}"))
            }
            Failure::Store(said) => Error::Other(said),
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
}

#[derive(Deserialize)]
struct Granted {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

/// The client of one account.
pub struct Client {
    app: App,
    hosts: Hosts,
    /// The key the configuration gives the account, under which its tokens are kept.
    account: String,
    exchange: Exchange,
    clock: Clock,
    store: Box<dyn TokenStore + Send>,
    /// Until when nothing is asked of the Web API, and whether it is the quota that said so.
    waits: Option<(u64, bool)>,
}

impl core::fmt::Debug for Client {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Client {{ account: {:?}, .. }}", self.account)
    }
}

impl Client {
    pub fn new(
        app: App,
        hosts: Hosts,
        account: &str,
        exchange: Exchange,
        clock: Clock,
        store: Box<dyn TokenStore + Send>,
    ) -> Self {
        Self {
            app,
            hosts,
            account: account.to_owned(),
            exchange,
            clock,
            store,
            waits: None,
        }
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    fn kept(&self) -> Result<Option<Kept>, Failure> {
        match self.store.load(&self.account).map_err(Failure::Store)? {
            Some(text) => Kept::from_text(&text).map(Some).map_err(Failure::Store),
            None => Ok(None),
        }
    }

    fn keep(&mut self, kept: &Kept) -> Result<(), Failure> {
        (self.store.save(&self.account, &kept.to_text())).map_err(Failure::Store)
    }

    /// How the account's sign-in stands now; none when it is not signed in.
    pub fn standing(&self) -> Result<Option<Standing>, Failure> {
        Ok(self.kept()?.map(|kept| kept.standing(self.now())))
    }

    /// Signs the account out on the node: its tokens are forgotten. The service keeps the listener's agreement,
    /// which the listener takes back in their account's settings.
    pub fn forget(&mut self) -> Result<(), Failure> {
        self.store.clear(&self.account).map_err(Failure::Store)
    }

    fn send(&self, request: &Request) -> Result<Response, Failure> {
        (self.exchange)(request).map_err(Failure::Unreachable)
    }

    /// Asks the token endpoint. `Ok(Err(word))` is its refusal by the word it gave (`invalid_grant`).
    fn token(&self, fields: &[(&str, &str)]) -> Result<Result<Granted, String>, Failure> {
        let response = self.send(&Request {
            method: Method::Post,
            url: format!("{}/api/token", self.hosts.accounts),
            headers: vec![(
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            )],
            body: Some(form(fields)),
        })?;
        if response.status == 200 {
            return serde_json::from_slice(&response.body).map(Ok).map_err(|_| {
                Failure::Unexpected {
                    status: 200,
                    said: "without tokens".into(),
                }
            });
        }
        #[derive(Deserialize)]
        struct Refusal {
            error: String,
        }
        match serde_json::from_slice::<Refusal>(&response.body) {
            Ok(refusal) if response.status == 400 => Ok(Err(refusal.error)),
            Ok(refusal) => Err(Failure::Unexpected {
                status: response.status,
                said: word(&refusal.error),
            }),
            Err(_) => Err(Failure::Unexpected {
                status: response.status,
                said: String::new(),
            }),
        }
    }

    /// Finishes a sign-in with what the listener pasted: takes the code out of it, changes it for tokens with the
    /// proof key, keeps them with the time as the day of the sign-in, and asks the service who signed in, which
    /// also shows whether it lets the account use the app.
    pub fn finish(&mut self, pending: &Pending, pasted: &str) -> Result<Me, Failure> {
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
                    said: word(&refused),
                });
            }
        };
        let Some(refresh) = granted.refresh_token else {
            return Err(Failure::Unexpected {
                status: 200,
                said: "without a refresh token".into(),
            });
        };
        self.keep(&Kept {
            access: granted.access_token,
            access_until: now.saturating_add(granted.expires_in),
            refresh,
            signed_in: now,
            scope: granted.scope.unwrap_or_default(),
        })?;
        self.waits = None;
        self.me()
    }

    /// Gets a new access token with the refresh token, and keeps the new refresh token if the service gives one.
    fn renew(&mut self, kept: &Kept) -> Result<Kept, Failure> {
        let now = self.now();
        let granted = self.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &kept.refresh),
            ("client_id", &self.app.client_id),
        ])?;
        match granted {
            Ok(granted) => {
                let renewed = Kept {
                    access: granted.access_token,
                    access_until: now.saturating_add(granted.expires_in),
                    refresh: granted
                        .refresh_token
                        .unwrap_or_else(|| kept.refresh.clone()),
                    signed_in: kept.signed_in,
                    scope: granted.scope.unwrap_or_else(|| kept.scope.clone()),
                };
                self.keep(&renewed)?;
                Ok(renewed)
            }
            Err(refused) if refused == "invalid_grant" => {
                let why = match kept.standing(now) {
                    Standing::Due => Why::RanOut,
                    Standing::Holds { .. } | Standing::EndsSoon { .. } => Why::TakenBack,
                };
                self.forget()?;
                Err(Failure::SignInNeeded(why))
            }
            Err(refused) => Err(Failure::Unexpected {
                status: 400,
                said: word(&refused),
            }),
        }
    }

    /// Asks the Web API with GET for a path under `/v1`, as `/me`, and gives the JSON of its answer.
    pub fn get(&mut self, path: &str) -> Result<serde_json::Value, Failure> {
        let now = self.now();
        if let Some((until, quota)) = self.waits {
            match until.checked_sub(now) {
                Some(left) if left > 0 => {
                    let seconds = u32::try_from(left).unwrap_or(u32::MAX);
                    return Err(match quota {
                        true => Failure::QuotaExceeded { seconds },
                        false => Failure::RateLimited { seconds },
                    });
                }
                _ => self.waits = None,
            }
        }
        let Some(mut kept) = self.kept()? else {
            return Err(Failure::SignInNeeded(Why::NeverSignedIn));
        };
        if now.saturating_add(RENEW_BEFORE) >= kept.access_until {
            kept = self.renew(&kept)?;
        }
        let mut response = self.ask(path, &kept)?;
        if response.status == 401 {
            kept = self.renew(&kept)?;
            response = self.ask(path, &kept)?;
            if response.status == 401 {
                // A token the service has just given and does not take: asking again would not end.
                self.forget()?;
                return Err(Failure::SignInNeeded(Why::TakenBack));
            }
        }
        match response.status {
            200 => serde_json::from_slice(&response.body).map_err(|_| Failure::Unexpected {
                status: 200,
                said: "with a body that is not JSON".into(),
            }),
            429 => {
                let seconds = (response.header("retry-after"))
                    .and_then(|value| value.trim().parse::<u32>().ok())
                    .unwrap_or(WAIT_UNSAID)
                    .max(1);
                let quota = said(&response).reason.as_deref() == Some("QUOTA_EXCEEDED");
                self.waits = Some((self.now().saturating_add(u64::from(seconds)), quota));
                Err(match quota {
                    true => Failure::QuotaExceeded { seconds },
                    false => Failure::RateLimited { seconds },
                })
            }
            403 => Err(Failure::NotAllowed(said(&response).message)),
            status => Err(Failure::Unexpected {
                status,
                said: said(&response).message,
            }),
        }
    }

    fn ask(&self, path: &str, kept: &Kept) -> Result<Response, Failure> {
        self.send(&Request {
            method: Method::Get,
            url: format!("{}/v1{path}", self.hosts.api),
            headers: vec![("Authorization".into(), format!("Bearer {}", kept.access))],
            body: None,
        })
    }

    /// Who is signed in: the first question after a sign-in, which every account that may use the app is answered.
    pub fn me(&mut self) -> Result<Me, Failure> {
        let answer = self.get("/me")?;
        let text = |name: &str| answer.get(name).and_then(|value| value.as_str());
        match text("account_id").or(text("id")) {
            Some(account) => Ok(Me {
                account: account.to_owned(),
                name: text("display_name").map(str::to_owned),
            }),
            None => Err(Failure::Unexpected {
                status: 200,
                said: "without the account's identifier".into(),
            }),
        }
    }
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

/// A word of the service, as `invalid_client`, kept short and plain so that an answer cannot write into a log.
fn word(text: &str) -> String {
    (text.chars())
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(40)
        .collect()
}

/// A sentence of the service without control characters, and no longer than a line.
fn sentence(text: &str) -> String {
    (text.chars())
        .filter(|c| !c.is_control())
        .take(120)
        .collect()
}
