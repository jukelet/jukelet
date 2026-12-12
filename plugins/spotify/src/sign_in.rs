//! The start of a sign-in and what the listener brings back from it (F-SRC-9).
//!
//! The service signs a listener in with the authorisation code flow and a proof key ([`crate::pkce`]): the node makes
//! an address, the listener opens it in a browser and agrees, and the service sends the browser to the redirect
//! address the household registered for its app, with a code and the sign-in's state in its query. A node has no
//! address the service would send a browser to: it takes HTTPS, or plain HTTP to a loopback address written as a
//! number (`127.0.0.1`, `[::1]`), and nothing else. So the household registers the project's relay page
//! ([`REDIRECT`]), which keeps nothing: when the state names the origin of a page on a local network, it sends the
//! browser on to that page with the answer's fields, and otherwise it shows the whole address for the listener to
//! copy and give to the node. Either way the answer is taken only with the state the host gave the sign-in. The code
//! is worth nothing without the verifier, which never leaves the node.

use crate::http::{fields, form, sentence, word};
use crate::pkce;

/// The redirect address a household registers for its app unless its configuration names another: the project's relay
/// page, the same for every household (ADR 0039). Renewing a sign-in names no redirect address, so an account signed
/// in through another one stays signed in when the household changes it.
pub const REDIRECT: &str = "https://auth.jukelet.org/callback";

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

/// Whether an address can be the redirect address of the app: one the service takes, which is HTTPS, or plain HTTP
/// to `127.0.0.1` or `[::1]`, and one the node can know again in what a listener pastes, which is an address
/// without a query, a fragment or a user's name.
pub fn redirect_allowed(address: &str) -> Result<(), String> {
    let refused = |why: &str| {
        Err(format!(
            "the redirect address '{}' {why}",
            sentence(address)
        ))
    };
    if address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return refused("has a space or a character that is not seen");
    }
    if address.contains('#') {
        return refused("has a fragment");
    }
    if address.contains('?') {
        return refused(
            "has a query, by which the node could not tell it from what the service adds",
        );
    }
    let Some((scheme, rest)) = address.split_once("://") else {
        return refused("is not an address over https or http");
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return refused("names a user");
    }
    // The host and the port: `[::1]:8721` has its colons inside the brackets.
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((inside, after)) => (format!("[{inside}]"), after),
            None => return refused("has a bracket that is not closed"),
        },
        None => match authority.find(':') {
            Some(at) => (authority[..at].to_owned(), &authority[at..]),
            None => (authority.to_owned(), ""),
        },
    };
    let port = match port.strip_prefix(':') {
        Some(digits) => digits.chars().all(|c| c.is_ascii_digit()) && digits.parse::<u16>().is_ok(),
        None => port.is_empty(),
    };
    if !port {
        return refused("has a port that is not a number");
    }
    // A name of letters, digits, dots and hyphens, or an address of the sixth version in its brackets.
    let named = |host: &str| match host.strip_prefix('[') {
        Some(inside) => inside.strip_suffix(']').is_some_and(|inside| {
            !inside.is_empty()
                && (inside.chars()).all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
        }),
        None => host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'),
    };
    match (scheme, host.as_str()) {
        ("https", "") => refused("names no host"),
        ("https", host) if named(host) => Ok(()),
        ("https", _) => refused("names a host in letters the node does not take"),
        ("http", "127.0.0.1" | "[::1]") => Ok(()),
        ("http", "localhost") => {
            refused("names 'localhost', which the service refuses: write 127.0.0.1")
        }
        _ => refused("is taken by the service only over https, or over http to 127.0.0.1 or [::1]"),
    }
}

/// An address as it is compared: a browser writes the scheme and the host in small letters, gives an address
/// without a path the path `/`, leaves out the port that is the scheme's own (443 for `https`, 80 for `http`),
/// and may show or copy an address without its scheme, which is then taken to be `scheme`.
fn normal(address: &str, scheme: &str) -> String {
    let (scheme, rest) = address.split_once("://").unwrap_or((scheme, address));
    let scheme = scheme.to_ascii_lowercase();
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = match path {
        "" => "/",
        path => path,
    };
    let authority = authority.to_ascii_lowercase();
    let own = match scheme.as_str() {
        "https" => ":443",
        "http" => ":80",
        _ => ":",
    };
    let authority = authority.strip_suffix(own).unwrap_or(&authority);
    format!("{scheme}://{authority}{path}")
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
    /// Which sign-in of its client this is: a client finishes only the one it began last, so that tokens of a
    /// sign-in that was begun again are not kept ([`crate::client::Client::begin`]). None for a sign-in begun
    /// without a client, which any client finishes.
    pub(crate) number: Option<u64>,
}

/// The verifier is the secret of the sign-in and is not shown.
impl core::fmt::Debug for Pending {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Pending {{ state: {:?}, .. }}", self.state)
    }
}

/// Starts a sign-in: makes the proof key from random bytes and writes the address to open, with the state the host
/// gave the sign-in.
pub fn begin(
    app: &App,
    hosts: &Hosts,
    verifier: &[u8; pkce::VERIFIER_BYTES],
    state: &str,
) -> Pending {
    let verifier = pkce::verifier(verifier);
    let state = state.to_owned();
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
        number: None,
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
    /// did not agree. It comes out of pasted text, so it is cut to what a word is.
    Refused(String),
    /// The address has neither a code nor a refusal.
    NoCode,
    /// A code alone, without the address it came in: it carries no state, so it could be the answer to anyone's
    /// sign-in.
    CodeAlone,
}

impl Pending {
    /// The code in what was brought back: the whole address the browser was sent to, as the listener copies it
    /// from the relay page or the address bar, or the fields of its query alone from the `?` on, as the node's page
    /// that the relay page sent the browser to hands them over. Either is checked against this sign-in's state; a
    /// code alone carries none and is not taken.
    pub fn code(&self, brought: &str) -> Result<String, NotACode> {
        let brought = brought.trim();
        if brought.is_empty() {
            return Err(NotACode::Empty);
        }
        let query = match brought.split_once('?') {
            Some(("", query)) => query,
            Some((address, query)) => {
                let scheme = self.redirect.split("://").next().unwrap_or_default();
                if normal(address, scheme) != normal(&self.redirect, scheme) {
                    return Err(NotACode::NotTheRedirect);
                }
                query
            }
            // The service's codes are letters, digits, hyphens and underscores.
            None if (brought.chars())
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
            {
                return Err(NotACode::CodeAlone);
            }
            None => return Err(NotACode::NotTheRedirect),
        };
        let query = query.split('#').next().unwrap_or_default();
        let fields = fields(query);
        let field = |name: &str| {
            (fields.iter())
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.as_str())
        };
        // Compared in a time that does not say how much of a guess was right.
        if !field("state").is_some_and(|state| same(state.as_bytes(), self.state.as_bytes())) {
            return Err(NotACode::AnotherSignIn);
        }
        if let Some(error) = field("error") {
            return Err(NotACode::Refused(word(error)));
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

/// Whether two byte strings are the same, compared in a time that depends on their lengths only.
fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && (left.iter().zip(right)).fold(0, |differ, (left, right)| differ | (left ^ right)) == 0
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

    /// The state the host gives a sign-in begun in the WebUI: a check and the origin of the page.
    const STATE: &str = "q5Lr0ZbX8wVpT2dHn6cY1A.aHR0cDovLzE5Mi4wLjIuNzo3ODc4";

    fn pending() -> Pending {
        begin(&app(), &Hosts::default(), &[7; pkce::VERIFIER_BYTES], STATE)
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
        assert_eq!(state, STATE);
        assert_eq!(
            pending.code(&format!("  {REDIRECT}?code=made-up_code-1&state={state}\n")),
            Ok("made-up_code-1".to_owned())
        );
        // The fields alone, as the node's page hands them over, with the state.
        assert_eq!(
            pending.code(&format!("?code=made-up_code-1&state={state}")),
            Ok("made-up_code-1".to_owned())
        );
        assert_eq!(
            pending.code(&format!("?error=access_denied&state={state}")),
            Err(NotACode::Refused("access_denied".to_owned()))
        );
        // A code alone carries no state: it is not taken, nor fields without the state or with another.
        assert_eq!(pending.code("made-up_code-1"), Err(NotACode::CodeAlone));
        for brought in [
            "?code=made-up_code-1".to_owned(),
            "?code=made-up_code-1&state=".to_owned(),
            format!("?code=made-up_code-1&state={}", &state[..state.len() - 1]),
            format!("?code=made-up_code-1&state={state}x"),
            "?code=made-up_code-1&state=q5Lr0ZbX8wVpT2dHn6cY1A".to_owned(),
        ] {
            assert_eq!(
                pending.code(&brought),
                Err(NotACode::AnotherSignIn),
                "{brought}"
            );
        }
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
        // A refusal is a word, whatever was pasted in its place.
        let pasted = format!(
            "{REDIRECT}?error=made%0Aup%E2%80%AE{}&state={state}",
            "x".repeat(100)
        );
        let Err(NotACode::Refused(word)) = pending.code(&pasted) else {
            panic!("a refusal");
        };
        assert_eq!(word, format!("madeup{}", "x".repeat(34)));
    }

    #[test]
    fn the_pasted_address_is_known_as_a_browser_writes_it() {
        let with = |redirect: &str| {
            let app = App {
                redirect: redirect.into(),
                ..app()
            };
            assert_eq!(app.check(), Ok(()), "{redirect}");
            begin(&app, &Hosts::default(), &[7; pkce::VERIFIER_BYTES], STATE)
        };
        // A browser gives an address without a path the path `/`.
        let pending = with("https://example.org");
        let state = pending.state().to_owned();
        for pasted in [
            format!("https://example.org/?code=made-up&state={state}"),
            format!("https://example.org?code=made-up&state={state}"),
            format!("HTTPS://Example.ORG/?code=made-up&state={state}"),
            format!("example.org/?code=made-up&state={state}#_"),
        ] {
            assert_eq!(pending.code(&pasted), Ok("made-up".to_owned()), "{pasted}");
        }
        for pasted in [
            format!("https://example.org/other?code=made-up&state={state}"),
            format!("http://example.org/?code=made-up&state={state}"),
            format!("https://example.org.example.net/?code=made-up&state={state}"),
        ] {
            assert_eq!(
                pending.code(&pasted),
                Err(NotACode::NotTheRedirect),
                "{pasted}"
            );
        }
        // A registered address that names the port of its scheme, which a browser leaves out.
        let pending = with("https://example.org:443/sign-in");
        let state = pending.state().to_owned();
        assert_eq!(
            pending.code(&format!(
                "https://example.org/sign-in?code=made-up&state={state}"
            )),
            Ok("made-up".to_owned())
        );
        assert_eq!(
            pending.code(&format!(
                "https://example.org:8443/sign-in?code=made-up&state={state}"
            )),
            Err(NotACode::NotTheRedirect)
        );
        // The address the project names, copied without its scheme; the path is compared as it is written.
        let pending = with(REDIRECT);
        let state = pending.state().to_owned();
        assert_eq!(
            pending.code(&format!(
                "auth.jukelet.org/callback?code=made-up&state={state}"
            )),
            Ok("made-up".to_owned())
        );
        assert_eq!(
            pending.code(&format!(
                "auth.jukelet.org/Callback?code=made-up&state={state}"
            )),
            Err(NotACode::NotTheRedirect)
        );
        // The loopback address a household registered before the relay page existed, which it may still name.
        let pending = with("http://127.0.0.1:8721/jukelet");
        let state = pending.state().to_owned();
        assert_eq!(
            pending.code(&format!(
                "127.0.0.1:8721/jukelet?code=made-up&state={state}"
            )),
            Ok("made-up".to_owned())
        );
    }

    #[test]
    fn a_redirect_address_is_one_the_service_takes() {
        for address in [
            REDIRECT,
            "http://127.0.0.1:8721/jukelet",
            "http://127.0.0.1/jukelet",
            "http://[::1]:8721/jukelet",
            "https://example.org/jukelet/sign-in",
            "https://example.org",
            "https://example.org:8443/",
            "https://[2001:db8::7]/sign-in",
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
            "example.org/sign-in",
            // What only looks like the loopback address.
            "http://127.0.0.1:80@example.org/x",
            "https://someone@example.org/x",
            "http://[::1]evil.example/",
            "http://[::1",
            "http://127.0.0.1:abc/",
            "http://127.0.0.1:99999/",
            "http://127.0.0.1:/",
            // What the node could not know again in a pasted address.
            "https://example.org/sign-in?from=jukelet",
            "https://example.org/sign in",
            "https://exa_mple.org/",
            "https://exa[mple.org/",
            "https://[]/",
            "https://[example]/",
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

    #[test]
    fn states_are_compared_whole() {
        assert!(same(b"", b""));
        assert!(same(STATE.as_bytes(), STATE.as_bytes()));
        assert!(!same(STATE.as_bytes(), &STATE.as_bytes()[1..]));
        let mut other = STATE.as_bytes().to_vec();
        for at in [0, 11, other.len() - 1] {
            other[at] ^= 1;
            assert!(!same(STATE.as_bytes(), &other), "a difference at {at}");
            other[at] ^= 1;
        }
    }
}
