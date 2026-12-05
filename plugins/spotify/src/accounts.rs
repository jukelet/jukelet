//! The source of a household's app with the accounts its configuration names (F-SRC-10).
//!
//! Every account has a client of its own, and the clients share the app's count of requests. The contract's calls
//! name no account yet (contract 0.10), so the library and the items are those of the default account, whoever
//! listens: with one account that is the account, and with several nothing is shown as another account's that is
//! not, since nothing of another account is shown. The other accounts are signed in, kept and said to the host all
//! the same, so that a call can be answered for them when the contract names the account of a call.
//!
//! A sign-in goes through the source (contract 0.10). It is begun without the service: the source makes the address
//! a person opens, with random bytes of the host's. It is finished with what the person brings back, the address
//! their browser was sent to or the code in it. What is brought back is read at once; the service is then asked on a
//! thread of its own, and the call is answered `timeout` until it has answered.

use crate::Spotify;
use crate::client::{Client, Failure};
use crate::pkce;
use crate::sign_in::{NotACode, Pending};
use jukelet_plugin_api::source::{AccountState, AuthBegun, AuthError, BringBack, SignedIn, Source};
use jukelet_plugin_api::tree_provider::TreeProvider;
use jukelet_plugin_api::types::{
    AccountId, Error, ExternalId, Item, ItemPage, Page, Picture, PlayableForm,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Random bytes of the host's, for the proof key and the state of a sign-in: it fills what it is given, or says
/// why it cannot.
pub type Random = Arc<dyn Fn(&mut [u8]) -> Result<(), String> + Send + Sync>;

/// What the service's answer to a sign-in came to, once it has come.
type Outcome = Arc<Mutex<Option<Result<SignedIn, AuthError>>>>;

/// The sign-in of one account, from its beginning to its outcome.
struct Signing {
    pending: Pending,
    /// What was brought back and is being checked with the service, with where the outcome comes.
    asked: Option<(String, Outcome)>,
}

/// The source of a household's app and its accounts.
pub struct Accounts {
    /// The client of each account, by the key the configuration gives the account, in the order of the keys.
    clients: Vec<(AccountId, Client)>,
    /// The library of the default account.
    library: Spotify,
    random: Random,
    /// The sign-ins that were begun and not finished, by the account.
    signing: HashMap<AccountId, Signing>,
}

impl core::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let accounts: Vec<&str> = self.keys().collect();
        write!(f, "Accounts {{ accounts: {accounts:?}, .. }}")
    }
}

impl Accounts {
    /// The source of these accounts, each with its client, of which `default` is the account of those whom nothing
    /// names one for. The service is asked on a thread of the source's own.
    pub fn new(
        clients: Vec<(AccountId, Client)>,
        default: &str,
        random: Random,
    ) -> Result<Self, String> {
        Self::with(clients, default, random, Spotify::new)
    }

    /// As [`new`](Self::new), with the library made of the default account's client by `library`: for tests, which
    /// ask the service at once.
    pub fn with(
        mut clients: Vec<(AccountId, Client)>,
        default: &str,
        random: Random,
        library: impl FnOnce(Client) -> Spotify,
    ) -> Result<Self, String> {
        clients.sort_by(|(one, _), (other, _)| one.cmp(other));
        if clients.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("an account is named twice".into());
        }
        let Some((_, client)) = clients.iter().find(|(account, _)| account == default) else {
            return Err(format!(
                "the default account '{default}' is none of the source's accounts"
            ));
        };
        Ok(Self {
            library: library(client.clone()),
            clients,
            random,
            signing: HashMap::new(),
        })
    }

    /// Shows the shelf of audiobooks among the roots (D177).
    #[must_use]
    pub fn with_audiobooks(mut self, audiobooks: bool) -> Self {
        self.library = self.library.with_audiobooks(audiobooks);
        self
    }

    /// The keys of the accounts, in their order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.clients.iter().map(|(account, _)| account.as_str())
    }

    /// A handle of the client of an account, as for a sign-in; none for a key the source does not have.
    pub fn client(&self, account: &str) -> Option<Client> {
        (self.clients.iter())
            .find(|(key, _)| key == account)
            .map(|(_, client)| client.clone())
    }
}

impl Source for Accounts {
    fn roots(&mut self) -> Result<Vec<Item>, Error> {
        Source::roots(&mut self.library)
    }

    fn get(&mut self, id: ExternalId) -> Result<Item, Error> {
        self.library.get(id)
    }

    fn children(&mut self, id: ExternalId, page: Page) -> Result<ItemPage, Error> {
        self.library.children(id, page)
    }

    fn forms(&mut self, id: ExternalId) -> Result<Vec<PlayableForm>, Error> {
        self.library.forms(id)
    }

    fn artwork(&mut self, id: ExternalId) -> Result<Picture, Error> {
        self.library.artwork(id)
    }

    /// Whether each account is signed in, from the tokens that are kept: the service is not asked. An account whose
    /// kept tokens cannot be read is not signed in.
    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        Ok((self.clients.iter())
            .map(|(account, client)| {
                let authorised = matches!(client.standing(), Ok(Some(_)));
                AccountState {
                    account: account.clone(),
                    authorised,
                    expires_at: client.ends().filter(|_| authorised),
                    not_kept: client.not_kept().filter(|_| authorised),
                }
            })
            .collect())
    }

    fn begin_auth(&mut self, account: AccountId) -> Result<AuthBegun, Error> {
        let client = self.client(&account).ok_or(Error::NotFound)?;
        let mut verifier = [0; pkce::VERIFIER_BYTES];
        let mut state = [0; pkce::STATE_BYTES];
        (self.random)(&mut verifier)
            .and_then(|()| (self.random)(&mut state))
            .map_err(|reason| Error::Other(format!("no random bytes for a sign-in: {reason}")))?;
        let pending = client.begin(&verifier, &state);
        let open = pending.address.clone();
        // A sign-in begun before for the account is over: its answer is not this one's.
        let asked = None;
        self.signing.insert(account, Signing { pending, asked });
        Ok(AuthBegun {
            open,
            bring_back: BringBack::RedirectedAddress,
        })
    }

    fn continue_auth(&mut self, account: AccountId, input: String) -> Result<SignedIn, AuthError> {
        let Some(mut client) = self.client(&account) else {
            return Err(AuthError::Failed(Error::NotFound));
        };
        let Some(signing) = self.signing.get_mut(&account) else {
            return Err(AuthError::NotBegun);
        };
        if let Some((asked, outcome)) = &signing.asked {
            let came = outcome
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            match came {
                // The service has not answered: the same answer waits, and another one waits for it.
                None if *asked == input => return Err(AuthError::Failed(Error::Timeout)),
                None => {
                    return Err(AuthError::Failed(Error::Other(
                        "what was brought back before is still being checked".into(),
                    )));
                }
                Some(outcome) => {
                    let same = *asked == input;
                    signing.asked = None;
                    // With the account signed in, or the service's refusal, the sign-in is over. After any other
                    // failure it still waits: the service may not have seen the code.
                    if matches!(outcome, Ok(_) | Err(AuthError::Refused(_))) {
                        self.signing.remove(&account);
                    }
                    if same {
                        return outcome;
                    }
                    if !self.signing.contains_key(&account) {
                        return Err(AuthError::NotBegun);
                    }
                }
            }
        }
        let signing = (self.signing.get_mut(&account)).ok_or(AuthError::NotBegun)?;
        // What was brought back is read first, which asks nobody.
        if let Err(not) = signing.pending.code(&input) {
            let refused = matches!(not, NotACode::Refused(_));
            let error = not_a_code(not);
            if refused {
                self.signing.remove(&account);
            }
            return Err(error);
        }
        let outcome = Outcome::default();
        let (pending, came) = (signing.pending.clone(), outcome.clone());
        let pasted = input.clone();
        let started = std::thread::Builder::new()
            .name("jukelet-spotify-sign-in".into())
            .spawn(move || {
                let finished = match client.finish(&pending, &pasted) {
                    Ok(signed_in) => Ok(SignedIn {
                        who: (signed_in.who.ok()).map(|me| me.name.unwrap_or(me.account)),
                    }),
                    Err(failure) => Err(failed(failure)),
                };
                *came.lock().unwrap_or_else(PoisonError::into_inner) = Some(finished);
            });
        if started.is_err() {
            return Err(AuthError::Failed(Error::Other(
                "no thread to ask the service".into(),
            )));
        }
        signing.asked = Some((input, outcome));
        Err(AuthError::Failed(Error::Timeout))
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        self.library.tree()
    }
}

/// Why what was brought back gives no code, as the contract says it.
fn not_a_code(not: NotACode) -> AuthError {
    let why = match not {
        NotACode::Empty => "nothing was brought back",
        NotACode::NotTheRedirect => {
            "it is not the address the service sends a browser to after a sign-in at this app; copy the whole \
             address from the browser's address bar"
        }
        NotACode::AnotherSignIn => {
            "it is the address of another sign-in than the one begun last; open the address given last"
        }
        NotACode::NoCode => "the address has no code in it; copy the whole address",
        NotACode::Refused(word) => {
            return AuthError::Refused(format!(
                "the service ended the sign-in with '{word}': it was not agreed to"
            ));
        }
    };
    AuthError::NotTheAnswer(why.into())
}

/// Why the service did not finish a sign-in, as the contract says it.
fn failed(failure: Failure) -> AuthError {
    match failure {
        Failure::NotACode(not) => not_a_code(not),
        Failure::CodeRefused => AuthError::Refused(
            "the service did not take the code: it was used before, is older than a few minutes, or is of \
             another sign-in"
                .into(),
        ),
        Failure::NotAllowed(said) => AuthError::Refused(format!(
            "the service refuses the account, which is not on the list of the app's users; the sign-in is \
             kept and holds once the account is on it: {said}"
        )),
        Failure::SignInNeeded(_) => {
            AuthError::Refused("the service took the sign-in back at once".into())
        }
        other => AuthError::Failed(other.into()),
    }
}
