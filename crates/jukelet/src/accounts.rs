//! `jukelet accounts`: the accounts of a running node's sources (F-SRC-10, D87 of `plan-0.4.md`), through the
//! operations `account.*` of its API.
//!
//! `notices` lists what the node has to say about them. `sign-in` signs one in: it asks the node to begin, shows the
//! address to open, takes what the person brings back and hands it to the node. `sign-out` has the node forget a
//! sign-in. `spotify-app` walks through the
//! registration of the app a household needs for Spotify, and checks what it can.
//!
//! What a person brings back from a sign-in is read from standard input and not taken as an argument, so that it
//! stays out of the shell's history: for a few minutes it is half of what signs the account in. The other half
//! never leaves the node.

use crate::Said;
use crate::status::{Problem, command_or_reason, read};
use jukelet_api::account::{Noticed, SignInBegun, SignInFinished, SignInState};
use jukelet_api::node::Described;
use serde_json::json;
use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

/// How long a source is given to ask its service once the answer of a sign-in is handed over, and how often the
/// node is asked meanwhile.
const FINISHING: Duration = Duration::from_secs(90);
const ASK_AGAIN: Duration = Duration::from_millis(500);

/// How many times an answer that is not the sign-in's may be given again.
const TRIES: usize = 5;

fn problem(said: impl core::fmt::Display) -> Said {
    Said {
        problems: format!("jukelet: {said}\n"),
        ..Said::default()
    }
}

/// `jukelet accounts notices`: what the node has to say about the accounts, one line each, with what to do.
pub fn notices(node: &str) -> Said {
    let noticed: Noticed = match read(node, "account.notices", "") {
        Ok(noticed) => noticed,
        Err(said) => return problem(said),
    };
    let mut out = String::new();
    for notice in &noticed.notices {
        let _ = writeln!(out, "{}", notice.message);
        if notice.kind != jukelet_api::account::NoticeKind::SignInNotKept {
            let _ = writeln!(
                out,
                "  sign in again: jukelet accounts sign-in {} {}",
                notice.source, notice.account
            );
        }
    }
    if out.is_empty() {
        out.push_str("No account needs anything.\n");
    }
    Said {
        out,
        ..Said::default()
    }
}

/// `jukelet accounts sign-in`: signs an account of a source in. What the person is to do is written to `screen` as
/// it comes; what they bring back is read from `typed`.
pub fn sign_in(
    node: &str,
    source: &str,
    account: &str,
    typed: &mut dyn BufRead,
    screen: &mut dyn Write,
) -> Said {
    let named = json!({ "source": source, "account": account });
    let begun = match command_or_reason(node, "account.sign-in.begin", &named) {
        Ok(begun) => serde_json::from_value::<SignInBegun>(begun),
        Err(refused) => return problem(refused.said),
    };
    let Ok(begun) = begun else {
        return problem("the node's answer to account.sign-in.begin is not understood");
    };
    // The one thing to bring back so far is the address the browser ends at.
    let jukelet_api::account::BringBack::RedirectedAddress = begun.bring_back;
    let _ = write!(
        screen,
        "Signing in the account '{account}' of the source '{source}'.\n\n\
         1. Open this address in a browser, on any device, and sign in to the service as the account meant:\n\n\
         {}\n\n\
         2. The service then sends the browser to an address that may not open: a page that cannot be reached\n   \
         is what to expect. Copy the whole address from the browser's address bar.\n\
         3. Paste it here and press Enter. An empty line gives up.\n\n",
        begun.open
    );
    for _ in 0..TRIES {
        let _ = write!(screen, "The address: ");
        let _ = screen.flush();
        let mut answer = String::new();
        if typed.read_line(&mut answer).is_err() || answer.trim().is_empty() {
            return problem(format!(
                "the sign-in was not finished; the account is as it was. To try again: jukelet accounts sign-in \
                 {source} {account}"
            ));
        }
        match finish(node, source, account, answer.trim()) {
            Ok(Some(who)) => {
                return Said {
                    out: format!(
                        "The account '{account}' of the source '{source}' is signed in as {who}.\n\
                         If that is not who was meant, sign in again with the browser signed in to the service \
                         as the other account.\n"
                    ),
                    ..Said::default()
                };
            }
            Ok(None) => {
                return Said {
                    out: format!(
                        "The account '{account}' of the source '{source}' is signed in.\n"
                    ),
                    ..Said::default()
                };
            }
            Err(refused) if refused.reason.as_deref() == Some("not-the-answer") => {
                let said = refused.message.unwrap_or(refused.said);
                let _ = writeln!(screen, "{said}");
            }
            Err(refused) => {
                let again = match refused.reason.as_deref() {
                    Some("unreachable" | "rate-limited") => {
                        " The sign-in still waits: run the command again later and paste the same address."
                    }
                    _ => "",
                };
                return problem(format!("{}{again}", refused.said));
            }
        }
    }
    problem(format!(
        "the sign-in was not finished after {TRIES} tries; the account is as it was"
    ))
}

/// `jukelet accounts sign-out`: signs an account of a source out on the node.
pub fn sign_out(node: &str, source: &str, account: &str) -> Said {
    let named = json!({ "source": source, "account": account });
    match command_or_reason(node, "account.sign-out", &named) {
        Ok(_) => Said {
            out: format!(
                "The account '{account}' of the source '{source}' is signed out on this node: its tiles play \
                 nothing until someone signs in again.\n\
                 The service still has the agreement the account gave the household's app; it is taken back in \
                 the account's settings at the service.\n"
            ),
            ..Said::default()
        },
        Err(refused) => problem(refused.said),
    }
}

/// Hands the answer of a sign-in to the node until the source has asked its service; who signed in, if the
/// service said.
fn finish(
    node: &str,
    source: &str,
    account: &str,
    answer: &str,
) -> Result<Option<String>, Problem> {
    let body = json!({ "source": source, "account": account, "answer": answer });
    let until = Instant::now() + FINISHING;
    loop {
        let finished = command_or_reason(node, "account.sign-in.finish", &body)?;
        let finished: SignInFinished = serde_json::from_value(finished).map_err(|_| {
            Problem::from(
                "the node's answer to account.sign-in.finish is not understood".to_owned(),
            )
        })?;
        match finished.state {
            SignInState::SignedIn => return Ok(finished.who),
            SignInState::Pending if Instant::now() < until => std::thread::sleep(ASK_AGAIN),
            SignInState::Pending => {
                return Err(Problem::from(format!(
                    "the source did not hear from its service within {FINISHING:?}; `jukelet accounts notices` \
                     says whether the account is signed in"
                )));
            }
        }
    }
}

/// The redirect address the Spotify plugin takes for a household's app unless the configuration names another.
/// The plugin is not this program's to link (ADR 0003), so the address is written here as well; a test holds the
/// two together, and the walk compares it with what the node's source uses.
const SPOTIFY_REDIRECT: &str = "http://127.0.0.1:8721/jukelet";

/// The value of a field of an address's query, read as a browser writes it: `%XX` for a byte and `+` for a space.
/// None when the address has no such field or it is not written so.
fn field(address: &str, name: &str) -> Option<String> {
    let (_, query) = address.split_once('?')?;
    let written = (query.split('&'))
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))?;
    let mut bytes = Vec::with_capacity(written.len());
    let mut rest = written.bytes();
    while let Some(byte) = rest.next() {
        match byte {
            b'%' => {
                let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
                let (high, low) = (digit(rest.next())?, digit(rest.next())?);
                bytes.push(u8::try_from(high * 16 + low).ok()?);
            }
            b'+' => bytes.push(b' '),
            other => bytes.push(other),
        }
    }
    String::from_utf8(bytes).ok()
}

/// `jukelet accounts spotify-app`: the registration of a household's app at Spotify, step by step, with the values
/// to paste there and into the configuration. A step that the program can check is checked before the next.
pub fn spotify_app(
    node: &str,
    source: &str,
    typed: &mut dyn BufRead,
    screen: &mut dyn Write,
) -> Said {
    const REDIRECT: &str = SPOTIFY_REDIRECT;
    let _ = write!(
        screen,
        "A household listens to Spotify through an app of its own, which one of its adults registers once.\n\
         The account that registers it needs Spotify Premium.\n\n\
         Step 1. Open https://developer.spotify.com/dashboard in a browser, sign in, and create an app:\n\n  \
         App name          any, as \"Jukebox at home\": the sign-in page shows it\n  \
         App description   any\n  \
         Redirect URI      {REDIRECT}\n                    \
         exactly so, with nothing after it\n\n\
         Agree to the developer terms there and save. If the form asks which API the app uses, it is the\n\
         Web API.\n\n\
         Step 2. The app's settings show its Client ID. Paste the Client ID here and press Enter (the client\n\
         secret is not needed and is never asked for). An empty line stops here.\n\n"
    );
    let client_id = loop {
        let _ = write!(screen, "Client ID: ");
        let _ = screen.flush();
        let mut line = String::new();
        if typed.read_line(&mut line).is_err() || line.trim().is_empty() {
            return problem("stopped before the app's client ID was given; nothing was changed");
        }
        // The dashboard shows a client ID as letters and digits; the node's source checks it again.
        let client_id = line.trim();
        if client_id.chars().all(|c| c.is_ascii_alphanumeric()) {
            break client_id.to_owned();
        }
        let _ = writeln!(
            screen,
            "That is not a client ID: it is letters and digits only, as the dashboard shows it."
        );
    };
    let _ = write!(
        screen,
        "\nStep 3. In the app's settings, under the tab for managing users, add each Spotify account that will\n\
         listen through the jukebox, by its name and the e-mail address of its Spotify account, the account\n\
         that registered the app among them. An app in development mode takes up to five. An account that is\n\
         not on the list signs in and is then refused.\n\n\
         Step 4. Put the source into the household's configuration, with a key of the household's choice for\n\
         each account (here `family`), and let the node read it:\n\n\
         sources:\n  {source}:\n    plugin: spotify\n    settings:\n      client-id: {client_id}\n    \
         accounts:\n      family: {{ label: \"The family's account\" }}\n    default-account: family\n\n\
         Press Enter when the node runs with it. It is checked next.\n"
    );
    let _ = screen.flush();
    let mut line = String::new();
    if typed.read_line(&mut line).is_err() {
        return problem("stopped before the node was checked");
    }
    let has: Described = match read(node, "node.overview", "") {
        Ok(has) => has,
        Err(said) => return problem(said),
    };
    let Some(found) = (has.sources.iter()).find(|details| details.source.to_string() == source)
    else {
        return problem(format!(
            "the node at {node} has no source '{source}' with accounts. `jukelet config check` says whether the \
             configuration is valid, and the node's log why a source did not start"
        ));
    };
    // A sign-in begun at the node names the app and the redirect address the node runs with: they are compared
    // with what was registered. It is not finished here, and one begun later takes its place.
    let Some(first) = found.accounts.first() else {
        return problem(format!("the source '{source}' has no accounts"));
    };
    let named = json!({ "source": source, "account": first.account });
    let begun = match command_or_reason(node, "account.sign-in.begin", &named) {
        Ok(begun) => serde_json::from_value::<SignInBegun>(begun).ok(),
        Err(refused) => return problem(refused.said),
    };
    let open = begun.map(|begun| begun.open).unwrap_or_default();
    if field(&open, "client_id").as_deref() != Some(client_id.as_str()) {
        return problem(format!(
            "the source '{source}' of the node does not run with the client ID given here: its `client-id` is \
             another app's, or the source is not a Spotify source"
        ));
    }
    if field(&open, "redirect_uri").as_deref() != Some(REDIRECT) {
        return problem(format!(
            "the source '{source}' has a `redirect` of its own in the configuration: that address, and not \
             {REDIRECT}, is what the app's Redirect URIs must have"
        ));
    }
    let mut out = format!(
        "The node runs the source '{source}' with this app and the redirect address registered for it.\n\n\
         Step 5. Sign each account in, with the browser signed in to Spotify as that account:\n\n"
    );
    for account in &found.accounts {
        let state = match account.signed_in {
            true => "signed in",
            false => "not signed in",
        };
        let _ = writeln!(
            out,
            "  jukelet accounts sign-in {source} {}    ({state})",
            account.account
        );
    }
    Said {
        out,
        ..Said::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_redirect_address_of_the_walk_is_the_plugins() {
        assert_eq!(SPOTIFY_REDIRECT, jukelet_plugin_spotify::sign_in::REDIRECT);
    }

    #[test]
    fn the_fields_of_an_address_are_read() {
        let open = "https://accounts.example/authorize?client_id=abc123&redirect_uri=http%3A%2F%2F127.0.0.1%3A8721%2Fjukelet&state=x";
        assert_eq!(field(open, "client_id").as_deref(), Some("abc123"));
        assert_eq!(
            field(open, "redirect_uri").as_deref(),
            Some("http://127.0.0.1:8721/jukelet")
        );
        assert_eq!(field(open, "code"), None);
        assert_eq!(field("no query", "client_id"), None);
        assert_eq!(field("https://a.example/?a=x+y%2", "a"), None);
        assert_eq!(
            field("https://a.example/?a=x+y%21", "a").as_deref(),
            Some("x y!")
        );
    }
}
