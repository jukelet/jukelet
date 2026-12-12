//! The sign-in and the client against a stand-in for the service's two hosts on this machine, reached through the
//! node's own client (ADR 0031). Every client ID, code, token and account here is made up, and no test reaches the
//! service.

mod common;

use common::{ACCOUNT, Host, Reply, Seen, Shared, exchange, json};
use jukelet_plugin_spotify::client::{
    ACCESS_HOLDS, ACCESS_HOLDS_AT_LEAST, Client, Clock, Failure, Me, NOT_TAKEN, RENEW_BEFORE,
    SignedIn, Why,
};
use jukelet_plugin_spotify::limits::{Budget, Limits, Urgency, WAIT_LONGEST, WAIT_UNSAID, WINDOW};
use jukelet_plugin_spotify::pkce;
use jukelet_plugin_spotify::sign_in::{App, Hosts, NotACode, Pending, REDIRECT, begin};
use jukelet_plugin_spotify::tokens::{Kept, Standing, TokenStore};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const CLIENT_ID: &str = "0123456789abcdef0123456789abcdef";
const DAY: u64 = 24 * 60 * 60;
const WAIT_UNSAID_SECONDS: u64 = WAIT_UNSAID as u64;
/// The time the tests start at.
const START: u64 = 1_800_000_000;
/// The state the host gives the sign-ins, as it gives one begun in the WebUI.
const STATE: &str = "Wm4dQe5u0nM3xL7vR2pK9g.aHR0cDovLzE5Mi4wLjIuNw";

/// The fields of the service's answer with the code `made-up-code`, as the node's page hands them over.
fn answer(pending: &Pending) -> String {
    format!("?code=made-up-code&state={}", pending.state())
}

/// The two hosts, a clock the test moves, a store, and the client of one account over them.
struct World {
    accounts: Host,
    api: Host,
    now: Arc<AtomicU64>,
    store: Shared,
    app: App,
    hosts: Hosts,
    limits: Limits,
    client: Client,
}

fn world() -> World {
    let (accounts, api) = (Host::start(), Host::start());
    let now = Arc::new(AtomicU64::new(START));
    let clock: Clock = {
        let now = now.clone();
        Arc::new(move || now.load(Ordering::SeqCst))
    };
    let store = Shared::default();
    let app = App {
        client_id: CLIENT_ID.into(),
        redirect: REDIRECT.into(),
    };
    let hosts = Hosts {
        accounts: accounts.url.clone(),
        api: api.url.clone(),
    };
    let limits = Limits::default();
    let client = Client::new(
        app.clone(),
        hosts.clone(),
        ACCOUNT,
        exchange(),
        clock,
        Box::new(store.clone()),
        limits.clone(),
    );
    World {
        accounts,
        api,
        now,
        store,
        app,
        hosts,
        limits,
        client,
    }
}

impl World {
    fn pending(&self) -> Pending {
        begin(&self.app, &self.hosts, &[3; pkce::VERIFIER_BYTES], STATE)
    }

    fn later(&self, seconds: u64) {
        self.now.fetch_add(seconds, Ordering::SeqCst);
    }

    /// The client of another account of the same app, or of the same account as a node that started again has it,
    /// over the same hosts, clock and store.
    fn client_of(&self, account: &str, limits: Limits) -> Client {
        let now = self.now.clone();
        Client::new(
            self.app.clone(),
            self.hosts.clone(),
            account,
            exchange(),
            Arc::new(move || now.load(Ordering::SeqCst)),
            Box::new(self.store.clone()),
            limits,
        )
    }

    /// Signs the account in at the time of the clock, with tokens numbered 1.
    fn signed_in(mut self) -> Self {
        self.accounts.will_say(granted(1, true));
        self.api.will_say(me());
        let pending = self.pending();
        let pasted = format!("{REDIRECT}?code=made-up-code&state={}", pending.state());
        self.client.finish(&pending, &pasted).expect("the sign-in");
        self
    }
}

/// The token endpoint's answer with tokens of a number, an hour long, with or without a new refresh token.
fn granted(number: u32, refresh: bool) -> Reply {
    let refresh = match refresh {
        true => format!(",\"refresh_token\":\"made-up-refresh-{number}\""),
        false => String::new(),
    };
    json(
        200,
        &format!(
            "{{\"access_token\":\"made-up-access-{number}\",\"token_type\":\"Bearer\",\"expires_in\":3600,\
             \"scope\":\"user-library-read user-read-playback-state\"{refresh}}}"
        ),
    )
}

/// Who the stand-in says is signed in.
fn made_up() -> Me {
    Me {
        account: "made-up-account-1".into(),
        name: Some("Made Up".into()),
        user: Some("made-up-user".into()),
    }
}

fn me() -> Reply {
    json(
        200,
        "{\"account_id\":\"made-up-account-1\",\"id\":\"made-up-user\",\"display_name\":\"Made Up\"}",
    )
}

fn invalid_grant() -> Reply {
    json(
        400,
        "{\"error\":\"invalid_grant\",\"error_description\":\"made up\"}",
    )
}

fn bearer(seen: &Seen) -> &str {
    seen.header("authorization").expect("a bearer token")
}

#[test]
fn a_pasted_address_signs_the_account_in() {
    let mut world = world();
    world.accounts.will_say(granted(1, true));
    world.api.will_say(me());
    let pending = world.pending();
    assert!(
        pending
            .address
            .starts_with(&format!("{}/authorize?", world.accounts.url))
    );

    let pasted = format!("{REDIRECT}?code=made-up-code&state={}", pending.state());
    assert_eq!(
        world.client.finish(&pending, &pasted),
        Ok(SignedIn {
            who: Ok(made_up()),
            not_kept: None,
        })
    );

    // The code is changed for tokens with the proof key, and without a secret.
    let asked = world.accounts.seen();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].line, "POST /api/token HTTP/1.1");
    assert_eq!(
        asked[0].header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(asked[0].header("authorization"), None);
    assert_eq!(
        asked[0].field("grant_type").as_deref(),
        Some("authorization_code")
    );
    assert_eq!(asked[0].field("code").as_deref(), Some("made-up-code"));
    assert_eq!(asked[0].field("redirect_uri").as_deref(), Some(REDIRECT));
    assert_eq!(asked[0].field("client_id").as_deref(), Some(CLIENT_ID));
    assert_eq!(asked[0].field("client_secret"), None);
    let verifier = asked[0].field("code_verifier").expect("the verifier");
    assert_eq!(verifier, pkce::verifier(&[3; pkce::VERIFIER_BYTES]));
    assert!(pending.address.contains(&pkce::challenge(&verifier)));

    // The tokens are kept with the time of the sign-in, and the first question is who signed in.
    assert_eq!(
        world.store.kept(),
        Some(Kept {
            access: "made-up-access-1".into(),
            access_until: START + 3600,
            refresh: "made-up-refresh-1".into(),
            signed_in: START,
            scope: "user-library-read user-read-playback-state".into(),
            day_unsure: false,
            app: Some(world.app.client_id.clone()),
        })
    );
    let asked = world.api.seen();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].line, "GET /v1/me HTTP/1.1");
    assert_eq!(bearer(&asked[0]), "Bearer made-up-access-1");
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::Holds { days: 180 }))
    );
}

#[test]
fn what_is_not_a_code_asks_the_service_nothing() {
    let mut world = world();
    let pending = world.pending();
    assert_eq!(
        world
            .client
            .finish(&pending, &format!("{REDIRECT}?code=made-up&state=another")),
        Err(Failure::NotACode(NotACode::AnotherSignIn))
    );
    assert_eq!(
        world.client.finish(
            &pending,
            &format!("{REDIRECT}?error=access_denied&state={}", pending.state())
        ),
        Err(Failure::NotACode(NotACode::Refused("access_denied".into())))
    );
    // A code alone says nothing of the sign-in it answers.
    assert_eq!(
        world.client.finish(&pending, "made-up-code"),
        Err(Failure::NotACode(NotACode::CodeAlone))
    );
    assert!(world.accounts.seen().is_empty());
    assert_eq!(world.store.kept(), None);
    assert_eq!(world.client.standing(), Ok(None));
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
    assert!(world.api.seen().is_empty());
}

#[test]
fn a_code_the_service_refuses_keeps_nothing() {
    let mut world = world();
    world.accounts.will_say(json(
        400,
        "{\"error\":\"invalid_grant\",\"error_description\":\"made up\"}",
    ));
    let pending = world.pending();
    assert_eq!(
        world.client.finish(&pending, &answer(&pending)),
        Err(Failure::CodeRefused)
    );
    assert_eq!(world.store.kept(), None);
    assert!(world.api.seen().is_empty());

    // Another refusal is said by its word, cut to what a word is.
    world
        .accounts
        .will_say(json(400, "{\"error\":\"invalid_client\\n injected line\"}"));
    assert_eq!(
        world.client.finish(&pending, &answer(&pending)),
        Err(Failure::Unexpected {
            status: 400,
            said: "invalid_clientinjectedline".into(),
        })
    );
}

#[test]
fn an_access_token_is_renewed_before_it_ends() {
    let mut world = world().signed_in();

    // While it holds, nothing is renewed.
    world.later(3600 - RENEW_BEFORE - 1);
    world.api.will_say(me());
    world.client.me().unwrap();
    assert_eq!(world.accounts.seen().len(), 1);

    // A minute before its end it is, and the service gives a new refresh token, which replaces the old one.
    world.later(1);
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    world.client.me().unwrap();
    let asked = world.accounts.seen();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].line, "POST /api/token HTTP/1.1");
    assert_eq!(
        asked[1].field("grant_type").as_deref(),
        Some("refresh_token")
    );
    assert_eq!(
        asked[1].field("refresh_token").as_deref(),
        Some("made-up-refresh-1")
    );
    assert_eq!(asked[1].field("client_id").as_deref(), Some(CLIENT_ID));
    assert_eq!(asked[1].header("authorization"), None);
    // A renewal names no redirect address: an account signed in through another one than the app has now stays
    // signed in.
    assert_eq!(asked[1].field("redirect_uri"), None);
    assert_eq!(
        bearer(world.api.seen().last().unwrap()),
        "Bearer made-up-access-2"
    );
    let kept = world.store.kept().unwrap();
    assert_eq!(kept.refresh, "made-up-refresh-2");
    assert_eq!(kept.access_until, START + 3600 - RENEW_BEFORE + 3600);
    // The six months still count from the sign-in.
    assert_eq!(kept.signed_in, START);

    // An answer without a refresh token keeps the one there is.
    world.later(3600);
    world.accounts.will_say(granted(3, false));
    world.api.will_say(me());
    world.client.me().unwrap();
    assert_eq!(
        world.accounts.seen()[2].field("refresh_token").as_deref(),
        Some("made-up-refresh-2")
    );
    let kept = world.store.kept().unwrap();
    assert_eq!(kept.access, "made-up-access-3");
    assert_eq!(kept.refresh, "made-up-refresh-2");
    assert_eq!(kept.signed_in, START);
}

#[test]
fn a_token_the_api_does_not_take_is_renewed_once() {
    let mut world = world().signed_in();
    world.api.will_say(json(
        401,
        "{\"error\":{\"status\":401,\"message\":\"made up: the token is not taken\"}}",
    ));
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    let asked = world.api.seen();
    assert_eq!(bearer(&asked[1]), "Bearer made-up-access-1");
    assert_eq!(bearer(&asked[2]), "Bearer made-up-access-2");

    // A token just given and still refused is said as it is, and is not asked with a third time. It ends
    // nothing: the token endpoint took the refresh token a moment ago, so the sign-in holds, and the tokens it
    // gave are kept for when the Web API is itself again.
    world.api.will_say(json(401, "{}"));
    world.accounts.will_say(granted(3, true));
    world.api.will_say(json(
        401,
        "{\"error\":{\"status\":401,\"message\":\"made up\"}}",
    ));
    let refused = world.client.me().unwrap_err();
    assert_eq!(
        refused,
        Failure::TokenRefused {
            seconds: WAIT_UNSAID,
            said: "made up".into(),
        }
    );
    // The host hears it as a service that cannot be asked for now, not as a sign-in that is needed.
    assert!(matches!(
        jukelet_plugin_api::types::Error::from(refused),
        jukelet_plugin_api::types::Error::Unreachable(_)
    ));
    assert_eq!(world.api.seen().len(), 5);
    assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-3");
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::Holds { days: 180 }))
    );
    // Asked again at once, the Web API is left alone: each try would cost a renewal at the token endpoint.
    world.later(WAIT_UNSAID_SECONDS - 1);
    assert_eq!(
        world.client.get(Urgency::Playback, "/me/player"),
        Err(Failure::TokenRefused {
            seconds: 1,
            said: "made up".into(),
        })
    );
    assert_eq!(world.api.seen().len(), 5);
    assert_eq!(world.accounts.seen().len(), 3);
    // A minute later it is asked, with the token that was kept.
    world.later(1);
    world.api.will_say(me());
    assert_eq!(world.client.me(), Ok(made_up()));
    assert_eq!(
        bearer(world.api.seen().last().unwrap()),
        "Bearer made-up-access-3"
    );
    assert_eq!(world.accounts.seen().len(), 3);
}

#[test]
fn a_sign_in_that_ended_is_ended_also_when_the_store_cannot_forget_it() {
    let mut world = world().signed_in();
    world.later(30 * DAY);
    world.store.forgets_nothing(true);
    world.accounts.will_say(invalid_grant());
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::TakenBack))
    );
    // The store still has the dead tokens; the client does not send them again.
    assert!(world.store.kept().is_some());
    let asked = world.accounts.seen().len();
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
    assert_eq!(world.client.standing(), Ok(None));
    assert_eq!(world.accounts.seen().len(), asked);
    // Signing out says that the store failed, and the account is signed out all the same.
    assert_eq!(
        world.client.forget(),
        Err(Failure::Store("the made-up store forgets nothing".into()))
    );
    // Once the store forgets again, it is made to, with the next thing the client is asked.
    world.store.forgets_nothing(false);
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
    assert_eq!(world.store.kept(), None);
}

#[test]
fn two_handles_of_a_client_are_one_client() {
    let mut world = world().signed_in();
    let mut other = world.client.clone();
    let generation = world.client.generation();
    // Tokens one handle renewed are the other's too, and the token endpoint's requests are counted with the
    // app's.
    world.later(ACCESS_HOLDS);
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert!(other.me().is_ok());
    assert_eq!(world.accounts.seen().len(), 2);
    assert_eq!(
        bearer(world.api.seen().last().unwrap()),
        "Bearer made-up-access-2"
    );
    assert_eq!(other.generation(), generation);
    // Signing out with one signs the other out, and both know the account may be another from now on.
    other.forget().unwrap();
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
    assert_ne!(world.client.generation(), generation);
    let signed_out = other.generation();
    let world = world.signed_in();
    assert_ne!(world.client.generation(), signed_out);
    assert_eq!(world.client.generation(), other.generation());

    // A request to the token endpoint takes its place in the app's count.
    let limits = Limits::with(Budget {
        all: 2,
        exploration: 2,
    });
    let mut client = world.client_of(ACCOUNT, limits);
    world.later(ACCESS_HOLDS);
    world.accounts.will_say(granted(5, true));
    world.api.will_say(me());
    assert!(client.get(Urgency::Exploration, "/me").is_ok());
    let asked = world.api.seen().len();
    assert!(matches!(
        client.get(Urgency::Exploration, "/me"),
        Err(Failure::Held { .. })
    ));
    assert_eq!(world.api.seen().len(), asked);
}

#[test]
fn a_sign_in_that_ran_out_is_known_from_invalid_grant() {
    let mut world = world().signed_in();
    world.later(179 * DAY);
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::EndsSoon { days: 1 }))
    );

    // On the day it is taken to end the tokens are still used: the service decides.
    world.later(DAY);
    assert_eq!(world.client.standing(), Ok(Some(Standing::Due)));
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(world.client.standing(), Ok(Some(Standing::Due)));

    // When the service refuses the refresh token, the sign-in ran out and the tokens are forgotten.
    world.later(3 * DAY);
    world.accounts.will_say(invalid_grant());
    assert_eq!(world.client.me(), Err(Failure::SignInNeeded(Why::RanOut)));
    assert_eq!(world.store.kept(), None);
    assert_eq!(world.client.standing(), Ok(None));

    // After that the service is asked nothing until someone signs in.
    let (accounts, api) = (world.accounts.seen().len(), world.api.seen().len());
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
    assert_eq!(world.accounts.seen().len(), accounts);
    assert_eq!(world.api.seen().len(), api);

    // Signing in again starts six new months.
    let world = world.signed_in();
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::Holds { days: 180 }))
    );
    assert_eq!(world.store.kept().unwrap().signed_in, START + 183 * DAY);
}

#[test]
fn a_refresh_token_refused_early_was_taken_back() {
    let mut world = world().signed_in();
    world.later(30 * DAY);
    world.accounts.will_say(invalid_grant());
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::TakenBack))
    );
    assert_eq!(world.store.kept(), None);
}

#[test]
fn too_many_requests_are_waited_out() {
    let mut world = world().signed_in();
    world.api.will_say((
        429,
        vec!["Retry-After: 7"],
        "{\"error\":{\"status\":429,\"message\":\"API rate limit exceeded\"}}".into(),
    ));
    assert_eq!(world.client.me(), Err(Failure::RateLimited { seconds: 7 }));

    // Until the time has passed the service is not asked again.
    let asked = world.api.seen().len();
    world.later(4);
    assert_eq!(world.client.me(), Err(Failure::RateLimited { seconds: 3 }));
    assert_eq!(world.api.seen().len(), asked);
    world.later(3);
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(world.api.seen().len(), asked + 1);
}

#[test]
fn a_quota_is_told_from_the_rate_limit() {
    let mut world = world().signed_in();
    world.api.will_say((
        429,
        vec!["Retry-After: 120"],
        "{\"status\":429,\"message\":\"Too many requests\",\"reason\":\"QUOTA_EXCEEDED\"}".into(),
    ));
    assert_eq!(
        world.client.me(),
        Err(Failure::QuotaExceeded { seconds: 120 })
    );
    world.later(119);
    assert_eq!(
        world.client.me(),
        Err(Failure::QuotaExceeded { seconds: 1 })
    );

    // An answer that names no time is waited for a minute.
    world.later(1);
    world.api.will_say(json(
        429,
        "{\"error\":{\"status\":429,\"message\":\"Too many requests\",\"reason\":\"QUOTA_EXCEEDED\"}}",
    ));
    assert_eq!(
        world.client.me(),
        Err(Failure::QuotaExceeded {
            seconds: WAIT_UNSAID
        })
    );
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::QuotaExceeded { seconds: 60 }),
        jukelet_plugin_api::types::Error::RateLimited(60)
    );
}

#[test]
fn a_wait_holds_for_every_account_of_the_app_and_has_an_end() {
    let mut world = world().signed_in();
    // A second account of the same app, signed in with the same made-up tokens.
    let text = world.store.load(ACCOUNT).unwrap().unwrap();
    world.store.clone().save("guest", &text).unwrap();
    let mut guest = world.client_of("guest", world.limits.clone());
    // And an account of another app, which the wait is not for.
    let mut elsewhere = world.client_of("guest", Limits::default());

    // A time without measure is cut to a day.
    world.api.will_say((
        429,
        vec!["Retry-After: 4294967295"],
        "{\"error\":{\"status\":429,\"message\":\"made up\"}}".into(),
    ));
    assert_eq!(
        world.client.me(),
        Err(Failure::RateLimited {
            seconds: WAIT_LONGEST
        })
    );
    let asked = world.api.seen().len();
    world.later(10);
    assert_eq!(
        guest.me(),
        Err(Failure::RateLimited {
            seconds: WAIT_LONGEST - 10
        })
    );
    assert_eq!(world.api.seen().len(), asked);
    world.api.will_say(me());
    assert!(elsewhere.me().is_ok());

    // After the day the service is asked again. The access token has ended meanwhile.
    world.later(u64::from(WAIT_LONGEST) - 10);
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(guest.me().is_ok());
}

#[test]
fn exploration_leaves_room_for_playback_in_the_count_of_requests() {
    let world = world().signed_in();
    let limits = Limits::with(Budget {
        all: 2,
        exploration: 1,
    });
    let mut client = world.client_of(ACCOUNT, limits.clone());
    world.api.will_say(me());
    assert!(client.get(Urgency::Exploration, "/me").is_ok());
    // A second request for a screen is not sent; one for playback is, and the next is not either.
    let asked = world.api.seen().len();
    let window = u32::try_from(WINDOW).unwrap();
    assert_eq!(
        client.get(Urgency::Exploration, "/me"),
        Err(Failure::Held { seconds: window })
    );
    assert_eq!(world.api.seen().len(), asked);
    world.api.will_say(me());
    assert!(client.get(Urgency::Playback, "/me").is_ok());
    assert_eq!(
        client.get(Urgency::Playback, "/me"),
        Err(Failure::Held { seconds: window })
    );
    assert_eq!(world.api.seen().len(), asked + 1);
    // A request the count holds back reads nothing from the store of tokens: that is looked at only for a request
    // that is sent.
    world.store.cannot_be_read(true);
    assert_eq!(
        client.get(Urgency::Playback, "/me"),
        Err(Failure::Held { seconds: window })
    );
    world.store.cannot_be_read(false);
    // The plugin's own count is no wait the service asked for: it ends with the window, and the host is told that
    // the answer has not come, not that the service asks to wait.
    assert_eq!(limits.waiting(START), None);
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::Held { seconds: window }),
        jukelet_plugin_api::types::Error::Timeout
    );
    world.later(WINDOW);
    world.api.will_say(me());
    assert!(client.get(Urgency::Exploration, "/me").is_ok());
}

#[test]
fn a_token_endpoint_that_says_wait_is_waited_for() {
    let mut world = world().signed_in();
    world.later(ACCESS_HOLDS);
    world.accounts.will_say((
        429,
        vec!["Retry-After: 30"],
        "{\"error\":\"made_up_too_many\"}".into(),
    ));
    assert_eq!(world.client.me(), Err(Failure::RateLimited { seconds: 30 }));
    let (accounts, api) = (world.accounts.seen().len(), world.api.seen().len());
    assert_eq!(api, 1, "the Web API is not asked with a token that ended");

    // Until the time has passed the token endpoint is not asked again, and the tokens stay.
    world.later(29);
    assert_eq!(world.client.me(), Err(Failure::RateLimited { seconds: 1 }));
    assert_eq!(world.accounts.seen().len(), accounts);
    assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-1");
    world.later(1);
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(world.client.me().is_ok());

    // A service that is not well is one that cannot be reached, at either host, and ends nothing.
    world.later(ACCESS_HOLDS);
    world.accounts.will_say(json(503, "not JSON"));
    assert_eq!(
        world.client.me(),
        Err(Failure::Unreachable("the service answered 503".into()))
    );
    world.accounts.will_say(granted(3, true));
    world.api.will_say(json(502, "{}"));
    assert_eq!(
        world.client.me(),
        Err(Failure::Unreachable("the service answered 502".into()))
    );
    assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-3");
}

#[test]
fn tokens_are_taken_however_the_token_endpoint_writes_them() {
    let mut world = world().signed_in();
    let answer = |number: u32, expires: &str| {
        json(
            200,
            &format!(
                "{{\"access_token\":\"made-up-access-{number}\",\"refresh_token\":\"made-up-refresh-{number}\",\
                 \"made_up_field\":[1,2]{expires}}}"
            ),
        )
    };
    let renewed = |world: &mut World, number: u32, expires: &str| {
        world.later(2 * ACCESS_HOLDS);
        world.accounts.will_say(answer(number, expires));
        world.api.will_say(me());
        assert!(world.client.me().is_ok(), "{expires}");
        let kept = world.store.kept().unwrap();
        assert_eq!(kept.refresh, format!("made-up-refresh-{number}"));
        // The scope the listener allowed stays when an answer does not repeat it.
        assert_eq!(kept.scope, "user-library-read user-read-playback-state");
        kept.access_until - world.now.load(Ordering::SeqCst)
    };
    assert_eq!(renewed(&mut world, 2, ",\"expires_in\":3600.0"), 3600);
    assert_eq!(renewed(&mut world, 3, ",\"expires_in\":\"1800\""), 1800);
    assert_eq!(renewed(&mut world, 4, ""), ACCESS_HOLDS);
    assert_eq!(renewed(&mut world, 5, ",\"expires_in\":null"), ACCESS_HOLDS);
    assert_eq!(renewed(&mut world, 6, ",\"expires_in\":-5"), ACCESS_HOLDS);
    assert_eq!(
        renewed(&mut world, 7, ",\"expires_in\":1e300"),
        4_000_000_000
    );

    // A token said to hold for less than it takes to renew one is not renewed with every request.
    let mut world = self::world().signed_in();
    assert_eq!(
        renewed(&mut world, 2, ",\"expires_in\":30"),
        ACCESS_HOLDS_AT_LEAST
    );
    let asked = world.accounts.seen().len();
    world.later(ACCESS_HOLDS_AT_LEAST - RENEW_BEFORE - 1);
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(world.accounts.seen().len(), asked);

    // An answer without an access token is none, and the tokens there are stay.
    world.later(ACCESS_HOLDS);
    world
        .accounts
        .will_say(json(200, "{\"token_type\":\"Bearer\"}"));
    assert_eq!(
        world.client.me(),
        Err(Failure::Unexpected {
            status: 200,
            said: "without tokens".into(),
        })
    );
    assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-2");
}

#[test]
fn renewed_tokens_outlive_a_store_that_fails() {
    let mut world = world().signed_in();
    world.later(ACCESS_HOLDS);
    world.store.refuses(true);
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    // The request is answered with the new token, and the client says the tokens are not kept.
    assert_eq!(world.client.me(), Ok(made_up()));
    // Without the store's words, which may name where on the node it keeps things.
    assert_eq!(world.client.not_kept().as_deref(), Some(NOT_TAKEN));
    assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-1");

    // The next renewal sends the refresh token the service gave last, not the one the store still has.
    world.later(ACCESS_HOLDS);
    world.accounts.will_say(granted(3, true));
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    let asked = world.accounts.seen();
    assert_eq!(
        asked.last().unwrap().field("refresh_token").as_deref(),
        Some("made-up-refresh-2")
    );
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::Holds { days: 179 }))
    );

    // Once the store takes things again it is given them with the next request, without asking the service.
    world.store.refuses(false);
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(world.client.not_kept(), None);
    assert_eq!(world.accounts.seen().len(), asked.len());
    let kept = world.store.kept().unwrap();
    assert_eq!(kept.refresh, "made-up-refresh-3");
    assert_eq!(kept.signed_in, START);
}

#[test]
fn a_sign_in_the_store_does_not_take_is_a_sign_in_all_the_same() {
    let mut world = world();
    world.store.refuses(true);
    world.accounts.will_say(granted(1, true));
    world.api.will_say(me());
    let pending = world.pending();
    assert_eq!(
        world.client.finish(&pending, &answer(&pending)),
        Ok(SignedIn {
            who: Ok(made_up()),
            not_kept: Some(NOT_TAKEN.into()),
        })
    );
    assert_eq!(world.store.kept(), None);
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    // Signing out forgets them in the memory too.
    world.client.forget().unwrap();
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
}

#[test]
fn a_sign_in_is_finished_when_the_tokens_came_whatever_comes_after() {
    // The service gives tokens and then does not say who signed in: the code is spent, so the sign-in is said to
    // be finished, with why the account is not known yet.
    let unknown = |reply: Reply, why: Failure| {
        let mut world = world();
        world.accounts.will_say(granted(1, true));
        world.api.will_say(reply);
        let pending = world.pending();
        assert_eq!(
            world.client.finish(&pending, &answer(&pending)),
            Ok(SignedIn {
                who: Err(why),
                not_kept: None,
            })
        );
        assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-1");
        world
    };
    unknown(
        json(503, "{}"),
        Failure::Unreachable("the service answered 503".into()),
    );
    unknown(
        json(200, "not JSON"),
        Failure::Unexpected {
            status: 200,
            said: "with a body that is not JSON".into(),
        },
    );
    let mut world = unknown(
        (429, vec!["Retry-After: 20"], "{}".into()),
        Failure::RateLimited { seconds: 20 },
    );
    world.later(20);
    world.api.will_say(me());
    assert_eq!(world.client.me(), Ok(made_up()));

    // A sign-in within a wait of the app: the code is changed for tokens, since it holds for minutes only, and
    // the Web API is not asked before the wait is over.
    let mut world = self::world();
    world.limits.wait(START, Some("600"), true);
    world.accounts.will_say(granted(1, true));
    let pending = world.pending();
    assert_eq!(
        world.client.finish(&pending, &answer(&pending)),
        Ok(SignedIn {
            who: Err(Failure::QuotaExceeded { seconds: 600 }),
            not_kept: None,
        })
    );
    assert!(world.api.seen().is_empty());
    assert!(world.store.kept().is_some());
}

#[test]
fn kept_tokens_that_cannot_be_read_ask_for_a_sign_in() {
    let mut world = world();
    (world.store.clone())
        .save(ACCOUNT, "{\"access\":\"made-up-acc")
        .unwrap();
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::Unreadable))
    );
    assert_eq!(
        world.client.standing(),
        Err(Failure::SignInNeeded(Why::Unreadable))
    );
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::SignInNeeded(Why::Unreadable)),
        jukelet_plugin_api::types::Error::AuthorisationNeeded
    );
    assert!(world.accounts.seen().is_empty() && world.api.seen().is_empty());
    // A sign-in replaces them.
    let world = world.signed_in();
    assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-1");
}

#[test]
fn an_account_the_service_refuses_is_said_so_and_stays_signed_in() {
    let mut world = world();
    world.accounts.will_say(granted(1, true));
    world.api.will_say(json(
        403,
        "{\"error\":{\"status\":403,\"message\":\"The account may not use this app\"}}",
    ));
    let pending = world.pending();
    assert_eq!(
        world.client.finish(&pending, &answer(&pending)),
        Err(Failure::NotAllowed(
            "The account may not use this app".into()
        ))
    );
    // The tokens are kept: once the household has put the account on the app's list, it need not sign in again.
    assert!(world.store.kept().is_some());
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
}

#[test]
fn a_service_that_cannot_be_reached_is_said_without_a_token() {
    let mut world = world().signed_in();
    let nowhere = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let mut client = Client::new(
        world.app.clone(),
        Hosts {
            accounts: nowhere.clone(),
            api: nowhere,
        },
        ACCOUNT,
        exchange(),
        {
            let now = world.now.clone();
            Arc::new(move || now.load(Ordering::SeqCst))
        },
        Box::new(world.store.clone()),
        Limits::default(),
    );
    let Err(Failure::Unreachable(said)) = client.me() else {
        panic!("the service is not there");
    };
    assert!(!said.contains("made-up"), "{said}");
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::Unreachable(said.clone())),
        jukelet_plugin_api::types::Error::Unreachable(said)
    );
    // Its tokens are kept, and it answers when the service is back.
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::SignInNeeded(Why::RanOut)),
        jukelet_plugin_api::types::Error::AuthorisationNeeded
    );
}

#[test]
fn a_renewal_under_way_undoes_neither_a_sign_in_nor_a_sign_out() {
    // What the token endpoint says to a renewal that was under way while something else happened to the
    // account.
    let made = world;
    for late in [granted(2, true), invalid_grant()] {
        // A sign-in of another account is finished while the renewal is under way.
        let mut world = made().signed_in();
        world.later(ACCESS_HOLDS);
        let held = world.accounts.hold();
        world.accounts.will_say(late.clone());
        let mut renewing = world.client.clone();
        let renewal = std::thread::spawn(move || renewing.me());
        common::until("the renewal to be asked for", || {
            (world.accounts.seen().len() == 2).then_some(())
        });
        world.accounts.will_say(granted(7, true));
        world.api.will_say(me());
        let pending = world.pending();
        let pasted = format!("{REDIRECT}?code=made-up-code&state={}", pending.state());
        world.client.finish(&pending, &pasted).expect("the sign-in");
        let generation = world.client.generation();
        // The one that renewed goes on with the tokens of the sign-in.
        world.api.will_say(me());
        held.let_go();
        assert!(renewal.join().unwrap().is_ok());
        assert_eq!(
            bearer(world.api.seen().last().unwrap()),
            "Bearer made-up-access-7"
        );
        assert_eq!(world.store.kept().unwrap().refresh, "made-up-refresh-7");
        assert_eq!(world.client.generation(), generation);
        assert!(world.client.standing().unwrap().is_some());

        // The account is signed out while the renewal is under way.
        let mut world = made().signed_in();
        world.later(ACCESS_HOLDS);
        let held = world.accounts.hold();
        world.accounts.will_say(late);
        let mut renewing = world.client.clone();
        let renewal = std::thread::spawn(move || renewing.me());
        common::until("the renewal to be asked for", || {
            (world.accounts.seen().len() == 2).then_some(())
        });
        world.client.forget().unwrap();
        let generation = world.client.generation();
        held.let_go();
        assert_eq!(
            renewal.join().unwrap(),
            Err(Failure::SignInNeeded(Why::NeverSignedIn))
        );
        assert_eq!(world.store.kept(), None);
        assert_eq!(world.client.standing(), Ok(None));
        assert_eq!(world.client.generation(), generation);
        assert_eq!(
            world.api.seen().len(),
            1,
            "nothing was asked with its tokens"
        );
    }
}

#[test]
fn a_sign_in_made_while_the_clock_is_not_trusted_has_no_day_it_ends_on() {
    let mut world = world();
    let sure = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let asked = sure.clone();
    world.client = (world.client_of(ACCOUNT, world.limits.clone()))
        .sure_when(Arc::new(move || asked.load(Ordering::SeqCst)));
    let mut world = world.signed_in();
    assert!(world.store.kept().unwrap().day_unsure);
    assert_eq!(world.client.standing(), Ok(Some(Standing::DayUnknown)));
    assert_eq!(world.client.ends(), None);
    let why = world.client.day_unsure().expect("why the day is not known");
    assert!(why.contains("clock was not synchronised"), "{why}");

    // However far the clock is from the day it would have counted, the sign-in is neither ending soon nor due.
    world.later(179 * DAY);
    assert_eq!(world.client.standing(), Ok(Some(Standing::DayUnknown)));
    // A renewal while the clock is trusted does not make the day known: the six months count from the sign-in,
    // and nothing says when that was.
    sure.store(true, Ordering::SeqCst);
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert!(world.store.kept().unwrap().day_unsure);
    assert_eq!(world.client.ends(), None);

    // When the service refuses the refresh token, the sign-in ended; whether it ran out is not said.
    world.later(ACCESS_HOLDS);
    world.accounts.will_say(invalid_grant());
    assert_eq!(world.client.me(), Err(Failure::SignInNeeded(Why::Ended)));

    // Signing in again with a clock that is trusted gives the day.
    let world = world.signed_in();
    assert!(!world.store.kept().unwrap().day_unsure);
    assert_eq!(world.client.day_unsure(), None);
    assert!(matches!(
        world.client.standing(),
        Ok(Some(Standing::Holds { days: 180 }))
    ));
}

#[test]
fn the_tokens_of_another_app_are_not_a_sign_in() {
    let mut world = world().signed_in();
    let signed_in_to = world.app.client_id.clone();
    assert_eq!(world.store.kept().unwrap().app, Some(signed_in_to.clone()));
    // The source is given another app, as when its `client-id` is changed in the configuration: what is kept is
    // the first app's. The account is not signed in, the service is asked nothing, and nothing is taken away.
    world.app.client_id = "fedcba9876543210fedcba9876543210".into();
    let mut other = world.client_of(ACCOUNT, world.limits.clone());
    let (accounts, api) = (world.accounts.seen().len(), world.api.seen().len());
    assert_eq!(other.standing(), Ok(None));
    assert_eq!(other.ends(), None);
    world.later(ACCESS_HOLDS);
    assert_eq!(other.me(), Err(Failure::SignInNeeded(Why::NeverSignedIn)));
    assert_eq!(
        (world.accounts.seen().len(), world.api.seen().len()),
        (accounts, api)
    );
    assert_eq!(world.store.kept().unwrap().app, Some(signed_in_to.clone()));
    // Given the first app again, the account is signed in as it was; a renewal keeps whose tokens they are.
    world.app.client_id = signed_in_to.clone();
    let mut first = world.client_of(ACCOUNT, world.limits.clone());
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(first.me().is_ok());
    assert_eq!(world.store.kept().unwrap().app, Some(signed_in_to));
    // What was kept before the app was recorded is taken for the app's own.
    let mut old = world.store.kept().unwrap();
    old.app = None;
    assert!(!old.to_text().contains("\"app\""));
    assert_eq!(Kept::from_text(&old.to_text()), Ok(old.clone()));
    // Until the service renews them, nothing says whose such tokens are; the renewal that succeeds records the
    // app it succeeded with, and from then on another app's client does not take them for its own.
    {
        use jukelet_plugin_spotify::tokens::TokenStore as _;
        world.store.clone().save(ACCOUNT, &old.to_text()).unwrap();
    }
    let mut first = world.client_of(ACCOUNT, world.limits.clone());
    assert!(!first.keeps_another_apps());
    world.later(ACCESS_HOLDS);
    world.accounts.will_say(granted(3, true));
    world.api.will_say(me());
    assert!(first.me().is_ok());
    assert_eq!(
        world.store.kept().unwrap().app,
        Some(world.app.client_id.clone())
    );
    world.app.client_id = "fedcba9876543210fedcba9876543210".into();
    let other = world.client_of(ACCOUNT, world.limits.clone());
    assert!(other.keeps_another_apps());
    assert_eq!(other.standing(), Ok(None));
}
