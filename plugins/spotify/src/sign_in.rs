//! The start of a sign-in and what the listener brings back from it (F-SRC-9, row B2 of the plan of 0.4).
//!
//! The service signs a listener in with the authorisation code flow and a proof key ([`crate::pkce`]): the node makes
//! an address, the listener opens it in a browser and agrees, and the service sends the browser to the redirect
//! address the household registered for its app, with a code in its query. A node has no address the service would
//! send a browser to: it takes HTTPS, or plain HTTP to a loopback address written as a number (`127.0.0.1`, `[::1]`),
//! and nothing else. Until the project has a page that hands the code on (D86), the household registers a loopback
//! address ([`REDIRECT`]). Nothing listens there on the listener's phone or computer, so the browser shows that it
//! cannot open the page and keeps the address, which the listener copies and gives to the node: the paste fallback.
//! The code is worth nothing without the verifier, which never leaves the node.

use crate::http::{fields, form};
use crate::pkce;

/// The redirect address a household registers for its app unless its configuration names another: plain HTTP to
/// the loopback address as a number, which the service allows, with a port so that no web server of the listener's
/// own machine is likely to answer there.
pub const REDIRECT: &str = "http://127.0.0.1:8721/jukelet";

/// What the plugin asks the listener to allow: to see and control what plays, to read the library and what the
/// account follows, to save to the library and follow (favourites written back), and to read private playlists.
/// A sign-in holds for the scopes it was made with; asking for more later means signing in again.
pub const SCOPES: &[&str] = &[
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-playback-position",
    "user-library-read",
    "user-library-modify",
    "user-follow-read",
    "user-follow-modify",
    "playlist-read-private",
    "playlist-read-collaborative",
];

/// The service's two hosts, without a slash at the end; tests name their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosts {
    /// Where a listener signs in and tokens are given.
    pub accounts: String,
    /// The Web API.
    pub api: String,
}

impl Default for Hosts {
    fn default() -> Self {
        Self {
            accounts: "https://accounts.spotify.com".into(),
            api: "https://api.spotify.com".into(),
        }
    }
}

/// The app a household registered with the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// The app's client ID. It is no secret, and with a proof key the app needs none.
    pub client_id: String,
    /// The redirect address registered for the app, exactly as registered.
    pub redirect: String,
}

impl App {
    /// Checks the app as configured: a client ID of letters and digits, and a redirect address the service takes.
    pub fn check(&self) -> Result<(), String> {
        if self.client_id.is_empty() || !self.client_id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(
                "the client ID is letters and digits, as the service's dashboard shows it".into(),
            );
        }
        redirect_allowed(&self.redirect)
    }
}

/// Whether the service takes an address as a redirect address: HTTPS, or plain HTTP to `127.0.0.1` or `[::1]`.
pub fn redirect_allowed(address: &str) -> Result<(), String> {
    let host_of = |rest: &str| -> String {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        match authority.strip_prefix('[') {
            Some(v6) => format!("[{}]", v6.split(']').next().unwrap_or_default()),
            None => authority.split(':').next().unwrap_or_default().to_owned(),
        }
    };
    if address.contains('#') {
        return Err(format!("the redirect address '{address}' has a fragment"));
    }
    if let Some(rest) = address.strip_prefix("https://") {
        return match host_of(rest).is_empty() {
            true => Err(format!("the redirect address '{address}' names no host")),
            false => Ok(()),
        };
    }
    match address.strip_prefix("http://").map(host_of).as_deref() {
        Some("127.0.0.1" | "[::1]") => Ok(()),
        Some("localhost") => Err(format!(
            "the service refuses 'localhost' in the redirect address '{address}': write 127.0.0.1"
        )),
        _ => Err(format!(
            "the service takes the redirect address '{address}' only over https, or over http to 127.0.0.1 or [::1]"
        )),
    }
}

/// A sign-in that was started and waits for the listener. It lives in the node's memory only; a node that restarts
/// meanwhile starts the sign-in again.
#[derive(Clone, PartialEq, Eq)]
pub struct Pending {
    /// The address the listener opens in a browser.
    pub address: String,
    pub(crate) state: String,
    pub(crate) verifier: String,
    pub(crate) redirect: String,
}

/// The verifier is the secret of the sign-in and is not shown.
impl core::fmt::Debug for Pending {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Pending {{ state: {:?}, .. }}", self.state)
    }
}

/// Starts a sign-in: makes the proof key and the state from random bytes and writes the address to open.
pub fn begin(
    app: &App,
    hosts: &Hosts,
    verifier: &[u8; pkce::VERIFIER_BYTES],
    state: &[u8; pkce::STATE_BYTES],
) -> Pending {
    let verifier = pkce::verifier(verifier);
    let state = pkce::base64url(state);
    let scope = SCOPES.join(" ");
    let query = form(&[
        ("client_id", &app.client_id),
        ("response_type", "code"),
        ("redirect_uri", &app.redirect),
        ("code_challenge_method", "S256"),
        ("code_challenge", &pkce::challenge(&verifier)),
        ("state", &state),
        ("scope", &scope),
    ]);
    Pending {
        address: format!("{}/authorize?{query}", hosts.accounts),
        state,
        verifier,
        redirect: app.redirect.clone(),
    }
}

/// Why what the listener pasted gives no code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotACode {
    /// Nothing was pasted.
    Empty,
    /// An address that is not the redirect address of this app, or text that is neither an address nor a code.
    NotTheRedirect,
    /// The address is of another sign-in: its state is not the one this sign-in was started with.
    AnotherSignIn,
    /// The service sent the browser back without a code and with this word, as `access_denied` when the listener
    /// did not agree.
    Refused(String),
    /// The address has neither a code nor a refusal.
    NoCode,
}

impl Pending {
    /// The code in what the listener pasted: the whole address the browser was sent to, which is checked against
    /// this sign-in, or the code alone, as someone who copied only that part gives it.
    pub fn code(&self, pasted: &str) -> Result<String, NotACode> {
        let pasted = pasted.trim();
        if pasted.is_empty() {
            return Err(NotACode::Empty);
        }
        let Some((address, query)) = pasted.split_once('?') else {
            // A code alone: the service's codes are letters, digits, hyphens and underscores.
            let code = pasted
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            return match code {
                true => Ok(pasted.to_owned()),
                false => Err(NotACode::NotTheRedirect),
            };
        };
        if address != self.redirect {
            return Err(NotACode::NotTheRedirect);
        }
        let query = query.split('#').next().unwrap_or_default();
        let fields = fields(query);
        let field = |name: &str| {
            (fields.iter())
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.as_str())
        };
        if field("state") != Some(self.state.as_str()) {
            return Err(NotACode::AnotherSignIn);
        }
        if let Some(error) = field("error") {
            return Err(NotACode::Refused(error.to_owned()));
        }
        match field("code") {
            Some(code) if !code.is_empty() => Ok(code.to_owned()),
            _ => Err(NotACode::NoCode),
        }
    }

    /// The state the address was written with, by which an answer is matched to its sign-in.
    pub fn state(&self) -> &str {
        &self.state
    }
}

/// The fields of the address a sign-in is opened at; for tests and for showing them to a household that checks
/// what it is asked to allow.
pub fn address_fields(address: &str) -> Vec<(String, String)> {
    let query = address.split_once('?').map_or("", |(_, query)| query);
    fields(query)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App {
            client_id: "0123456789abcdef0123456789abcdef".into(),
            redirect: REDIRECT.into(),
        }
    }

    fn pending() -> Pending {
        begin(
            &app(),
            &Hosts::default(),
            &[7; pkce::VERIFIER_BYTES],
            &[9; pkce::STATE_BYTES],
        )
    }

    #[test]
    fn the_address_asks_for_a_code_with_the_challenge_and_the_state() {
        let pending = pending();
        assert!(
            pending
                .address
                .starts_with("https://accounts.spotify.com/authorize?")
        );
        let fields = address_fields(&pending.address);
        let field = |name: &str| {
            (fields.iter())
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| panic!("the address has '{name}'"))
        };
        assert_eq!(field("client_id"), app().client_id);
        assert_eq!(field("response_type"), "code");
        assert_eq!(field("redirect_uri"), REDIRECT);
        assert_eq!(field("code_challenge_method"), "S256");
        assert_eq!(field("code_challenge"), pkce::challenge(&pending.verifier));
        assert_eq!(field("state"), pending.state());
        assert_eq!(field("scope"), SCOPES.join(" "));
        // The verifier stays on the node, and is not shown with the sign-in.
        assert!(!pending.address.contains(&pending.verifier));
        assert!(!format!("{pending:?}").contains(&pending.verifier));
    }

    #[test]
    fn the_pasted_address_gives_its_code_to_the_sign_in_it_belongs_to() {
        let pending = pending();
        let state = pending.state();
        assert_eq!(
            pending.code(&format!("  {REDIRECT}?code=made-up_code-1&state={state}\n")),
            Ok("made-up_code-1".to_owned())
        );
        assert_eq!(
            pending.code("made-up_code-1"),
            Ok("made-up_code-1".to_owned())
        );
        assert_eq!(
            pending.code(&format!("{REDIRECT}?code=made-up&state=someone-elses")),
            Err(NotACode::AnotherSignIn)
        );
        assert_eq!(
            pending.code(&format!("{REDIRECT}?code=made-up")),
            Err(NotACode::AnotherSignIn)
        );
        assert_eq!(
            pending.code(&format!("{REDIRECT}?error=access_denied&state={state}")),
            Err(NotACode::Refused("access_denied".to_owned()))
        );
        assert_eq!(
            pending.code(&format!("{REDIRECT}?state={state}")),
            Err(NotACode::NoCode)
        );
        assert_eq!(
            pending.code(&format!(
                "https://example.org/elsewhere?code=made-up&state={state}"
            )),
            Err(NotACode::NotTheRedirect)
        );
        assert_eq!(pending.code("not a code"), Err(NotACode::NotTheRedirect));
        assert_eq!(pending.code("  "), Err(NotACode::Empty));
    }

    #[test]
    fn a_redirect_address_is_one_the_service_takes() {
        for address in [
            REDIRECT,
            "http://127.0.0.1/jukelet",
            "http://[::1]:8721/jukelet",
            "https://example.org/jukelet/sign-in",
        ] {
            assert_eq!(redirect_allowed(address), Ok(()), "{address}");
        }
        for address in [
            "http://localhost:8721/jukelet",
            "http://jukelet.local/sign-in",
            "http://192.0.2.7/sign-in",
            "http://127.0.0.1.example.org/",
            "https:///nowhere",
            "https://example.org/sign-in#part",
            "jukelet://sign-in",
        ] {
            assert!(redirect_allowed(address).is_err(), "{address}");
        }
        assert!(app().check().is_ok());
        let unnamed = App {
            client_id: String::new(),
            ..app()
        };
        assert!(unnamed.check().is_err());
    }
}
