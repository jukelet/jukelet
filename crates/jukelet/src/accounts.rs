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
use std::time::Duration;

/// How long is waited before the node is asked again while its source asks the service, and how many times it is
/// asked again: a minute and a half in all.
const ASK_AGAIN: Duration = Duration::from_millis(500);
const PENDING_ASKS: u32 = 180;
/// How long is waited before what was brought back is sent again after the service could not be asked, and how
/// many times it is sent at most: a minute in all, so that a service that is down for longer ends the command.
const SEND_AGAIN: Duration = Duration::from_secs(10);
const SENDS: u32 = 7;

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
        // What is not kept is mended at the node, and a kept sign-in that nothing uses names its own command.
        use jukelet_api::account::NoticeKind;
        if !matches!(
            notice.kind,
            NoticeKind::SignInNotKept | NoticeKind::SignInKeptUnused
        ) {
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

/// `jukelet accounts sign-in`: begins a sign-in at the node, shows where to sign in, and hands what the person
/// brings back to the node.
pub fn sign_in(
    node: &str,
    source: &str,
    account: &str,
    typed: &mut dyn BufRead,
    screen: &mut dyn Write,
) -> Said {
    match begin(node, source, account) {
        Ok(begun) => bring_back(node, (source, account), &begun, typed, screen),
        Err(said) => said,
    }
}

/// Begins a sign-in of the account at the node, in place of one begun before for it.
fn begin(node: &str, source: &str, account: &str) -> Result<SignInBegun, Said> {
    let named = json!({ "source": source, "account": account });
    let begun = command_or_reason(node, "account.sign-in.begin", &named)
        .map_err(|refused| problem(refused.said))?;
    serde_json::from_value::<SignInBegun>(begun)
        .map_err(|_| problem("the node's answer to account.sign-in.begin is not understood"))
}

/// Shows where to sign in, takes what the person brings back and hands it to the node, until the account is
/// signed in or the sign-in is over.
fn bring_back(
    node: &str,
    (source, account): (&str, &str),
    begun: &SignInBegun,
    typed: &mut dyn BufRead,
    screen: &mut dyn Write,
) -> Said {
    // The one thing to bring back so far is the address the browser ends at.
    let jukelet_api::account::BringBack::RedirectedAddress = begun.bring_back;
    let _ = write!(
        screen,
        "Signing in the account '{account}' of the source '{source}'.\n\n\
         1. Open this address in a browser, on any device, and sign in to the service as the account meant:\n\n\
         {}\n\n\
         2. The service then sends the browser to a page of Jukelet's that shows the whole address it was sent\n   \
         to; copy it there. A page that cannot be reached is what to expect of an app whose redirect address\n   \
         is another: copy the whole address from the browser's address bar then.\n\
         3. Paste it here and press Enter. An empty line gives up.\n\n",
        begun.open
    );
    // Running the command again begins another sign-in, and what was brought back for this one is then refused:
    // said wherever this one is given up.
    let again = format!(
        "To try again: jukelet accounts sign-in {source} {account}. It gives a new address to open: the one above, \
         and what was pasted for it, no longer count then"
    );
    for _ in 0..TRIES {
        let _ = write!(screen, "The address: ");
        let _ = screen.flush();
        let mut answer = String::new();
        if typed.read_line(&mut answer).is_err() || answer.trim().is_empty() {
            return problem(format!(
                "the sign-in was not finished; the account is as it was. {again}"
            ));
        }
        let body = json!({ "source": source, "account": account, "answer": answer.trim() });
        let finished = finish(
            &mut |body| command_or_reason(node, "account.sign-in.finish", body),
            &mut std::thread::sleep,
            screen,
            &body,
        );
        match finished {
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
            // The sign-in is over at the node, or still waits there and was given up here: either way the next
            // one has a new address.
            Err(refused) => {
                return problem(format!(
                    "{}. `jukelet accounts notices` says whether the account is signed in. {again}",
                    refused.said.trim_end_matches('.')
                ));
            }
        }
    }
    problem(format!(
        "the sign-in was not finished after {TRIES} tries; the account is as it was. {again}"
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

/// Whether what the node answered to a finish says that the same may be sent again and may then be taken: the
/// service could not be asked, or the node's answer did not come, as when the source took longer than a request
/// may. The sign-in waits at the node meanwhile, and an account that was signed in after all is said to be.
fn worth_sending_again(refused: &Problem) -> bool {
    match refused.reason.as_deref() {
        Some("unreachable" | "rate-limited") => true,
        // No answer of the API at all.
        None => refused.message.is_none(),
        Some(_) => false,
    }
}

/// Hands what the person brought back to the node, with `ask`, until the node says that the account is signed in or
/// that the sign-in is over. While the source asks its service the node answers `pending`, and the same is sent
/// again a moment later; when the service could not be asked, it is sent again after [`SEND_AGAIN`], [`SENDS`]
/// times at most, with a line on the screen each time: beginning again would make what was brought back worthless.
fn finish(
    ask: &mut dyn FnMut(&serde_json::Value) -> Result<serde_json::Value, Problem>,
    wait: &mut dyn FnMut(Duration),
    screen: &mut dyn Write,
    body: &serde_json::Value,
) -> Result<Option<String>, Problem> {
    let (mut pending, mut sent) = (0, 1);
    loop {
        let finished = match ask(body) {
            Ok(finished) => finished,
            Err(refused) if worth_sending_again(&refused) && sent < SENDS => {
                let _ = writeln!(
                    screen,
                    "{}. The sign-in still waits: the same is sent again in {} s ({sent} of {} times).",
                    refused.said.trim_end_matches('.'),
                    SEND_AGAIN.as_secs(),
                    SENDS - 1
                );
                let _ = screen.flush();
                sent += 1;
                wait(SEND_AGAIN);
                continue;
            }
            Err(refused) => return Err(refused),
        };
        let finished: SignInFinished = serde_json::from_value(finished).map_err(|_| {
            Problem::from(
                "the node's answer to account.sign-in.finish is not understood".to_owned(),
            )
        })?;
        match finished.state {
            SignInState::SignedIn => return Ok(finished.who),
            SignInState::Pending if pending < PENDING_ASKS => {
                pending += 1;
                wait(ASK_AGAIN);
            }
            SignInState::Pending => {
                return Err(Problem::from(format!(
                    "the source did not hear from its service within {:?}",
                    ASK_AGAIN * PENDING_ASKS
                )));
            }
        }
    }
}

/// The redirect address the Spotify plugin takes for a household's app unless the configuration names another.
/// The plugin is not this program's to link (ADR 0003), so the address is written here as well; a test holds the
/// two together, and the walk compares it with what the node's source uses.
const SPOTIFY_REDIRECT: &str = "https://auth.jukelet.org/callback";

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
        "A household listens to Spotify through an app of its own, which one of its users registers once.\n\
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
        "\nStep 3. In the app's settings, under the tab for managing users, add each other Spotify account that\n\
         will listen through the jukebox, by its name and the e-mail address of its Spotify account: the account\n\
         that registered the app needs no entry. An app in development mode takes up to five. An account that is\n\
         neither the app's owner nor on the list signs in and is then refused.\n\n\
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
    if found.accounts.is_empty() {
        return problem(format!("the source '{source}' has no accounts"));
    }
    let listed = |out: &mut String, but: Option<&str>| {
        for account in
            (found.accounts.iter()).filter(|account| Some(account.account.as_str()) != but)
        {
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
    };
    // Whether the node runs the source with this app is read off the address of a sign-in. One is begun only
    // for an account that is to be signed in now, and only when the person says so: beginning takes the place of
    // a sign-in that someone may be half-way through.
    let Some(next) = found.accounts.iter().find(|account| !account.signed_in) else {
        let mut out = format!(
            "Every account of the source '{source}' is signed in already: the node runs it with an app that \
             works.\nTo sign one in again, with the browser signed in to Spotify as that account:\n\n"
        );
        listed(&mut out, None);
        return Said {
            out,
            ..Said::default()
        };
    };
    let account = next.account.as_str();
    let _ = write!(
        screen,
        "\nStep 5. Sign each account in, with the browser signed in to Spotify as that account.\n\
         The account '{account}' is not signed in. Press Enter to sign it in now: that begins its sign-in\n\
         again if one is under way. Type `later` and press Enter to stop here.\n"
    );
    let _ = screen.flush();
    let mut line = String::new();
    if typed.read_line(&mut line).is_err() || !line.trim().is_empty() {
        let mut out = "No sign-in was begun. To sign the accounts in:\n\n".to_owned();
        listed(&mut out, None);
        return Said {
            out,
            ..Said::default()
        };
    }
    let begun = match begin(node, source, account) {
        Ok(begun) => begun,
        Err(said) => return said,
    };
    // The address names the app and the redirect address the node runs with: they are compared with what was
    // registered before anyone is sent there.
    if field(&begun.open, "client_id").as_deref() != Some(client_id.as_str()) {
        return problem(format!(
            "the source '{source}' of the node does not run with the client ID given here: its `client-id` is \
             another app's, or the source is not a Spotify source"
        ));
    }
    if field(&begun.open, "redirect_uri").as_deref() != Some(REDIRECT) {
        return problem(format!(
            "the source '{source}' has a `redirect` of its own in the configuration: that address, and not \
             {REDIRECT}, is what the app's Redirect URIs must have"
        ));
    }
    let _ = writeln!(
        screen,
        "The node runs the source '{source}' with this app and the redirect address registered for it.\n"
    );
    let mut said = bring_back(node, (source, account), &begun, typed, screen);
    if found.accounts.len() > 1 {
        said.out.push_str("\nThe other accounts:\n\n");
        listed(&mut said.out, Some(account));
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finishes against a node that gives these answers one after another; what was said on the screen, how long
    /// was waited in all, and how many times the node was asked.
    fn finished(
        answers: Vec<Result<serde_json::Value, Problem>>,
    ) -> (Result<Option<String>, Problem>, String, Duration, usize) {
        let mut answers = answers.into_iter();
        let (mut asked, mut waited) = (0, Duration::ZERO);
        let mut screen = Vec::new();
        let body = json!({ "source": "music", "account": "kids", "answer": "made-up" });
        let finished = finish(
            &mut |sent| {
                assert_eq!(sent, &body, "the same is sent every time");
                asked += 1;
                answers
                    .next()
                    .expect("the node is asked no more than it has answers")
            },
            &mut |wait| waited += wait,
            &mut screen,
            &body,
        );
        (finished, String::from_utf8(screen).unwrap(), waited, asked)
    }

    fn refusal(reason: &str) -> Problem {
        Problem {
            kind: Some("unavailable".into()),
            reason: Some(reason.into()),
            said: format!("the node refused account.sign-in.finish: made up ({reason})"),
            message: Some(format!("made up ({reason})")),
        }
    }

    #[test]
    fn what_was_brought_back_is_sent_again_while_the_service_cannot_be_asked() {
        let pending = || Ok(json!({ "state": "pending" }));
        let signed_in = || Ok(json!({ "state": "signed-in", "who": "Made Up" }));
        // A service that cannot be reached, one that asks to wait, and an answer of the node that did not come: the
        // same is sent again each time, and the sign-in is finished without beginning again.
        let (who, said, waited, asked) = finished(vec![
            pending(),
            Err(refusal("unreachable")),
            Err(refusal("rate-limited")),
            Err(Problem::from(
                "the node at 127.0.0.1:1 did not answer".to_owned(),
            )),
            pending(),
            signed_in(),
        ]);
        assert_eq!(who.ok(), Some(Some("Made Up".to_owned())));
        assert_eq!(asked, 6);
        assert_eq!(waited, SEND_AGAIN * 3 + ASK_AGAIN * 2);
        assert_eq!(said.lines().count(), 3, "{said}");
        assert!(
            said.starts_with(
                "the node refused account.sign-in.finish: made up (unreachable). The sign-in still waits: the \
                 same is sent again in 10 s (1 of 6 times).\n"
            ),
            "{said}"
        );

        // It is not sent for ever: after a minute the refusal is the answer.
        let down = (0..SENDS).map(|_| Err(refusal("unreachable"))).collect();
        let (refused, said, waited, asked) = finished(down);
        assert_eq!(refused.unwrap_err().reason.as_deref(), Some("unreachable"));
        assert_eq!((asked, said.lines().count()), (7, 6));
        assert_eq!(waited, Duration::from_secs(60));

        // What ends the sign-in, or is not its answer, is said at once.
        for reason in [
            "not-the-answer",
            "not-begun",
            "refused-by-service",
            "failed",
        ] {
            let (refused, said, waited, asked) = finished(vec![Err(refusal(reason))]);
            assert_eq!(refused.unwrap_err().reason.as_deref(), Some(reason));
            assert_eq!((asked, said.as_str(), waited), (1, "", Duration::ZERO));
        }

        // A source that never hears from its service is not asked for ever either.
        let (refused, _, waited, _) = finished((0..=PENDING_ASKS).map(|_| pending()).collect());
        assert!(
            refused
                .unwrap_err()
                .said
                .contains("did not hear from its service within 90s")
        );
        assert_eq!(waited, Duration::from_secs(90));
    }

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
