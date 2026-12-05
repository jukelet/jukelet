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
//! thread of its own, and the call is answered `timeout` until it has answered. There is one such thread for an
//! account at a time. A sign-in begun again takes the place of the one before: what the service gives for the earlier
//! one is not kept, even if it was being asked. Once an account is signed in, that is the answer to whatever is
//! brought back for it, until a sign-in is begun again, so that an answer lost on its way is not a failure.

use crate::Spotify;
use crate::client::{Client, Failure};
use crate::pkce;
use crate::sign_in::{NotACode, Pending};
use jukelet_plugin_api::source::{AccountState, AuthBegun, AuthError, BringBack, SignedIn, Source};
use jukelet_plugin_api::tree_provider::TreeProvider;
use jukelet_plugin_api::types::{
    AccountId, Error, ExternalId, Item, ItemPage, Page, Picture, PlayableForm,
};
use std::sync::{Arc, Mutex, PoisonError};

/// Random bytes of the host's, for the proof key and the state of a sign-in: it fills what it is given, or says
/// why it cannot.
pub type Random = Arc<dyn Fn(&mut [u8]) -> Result<(), String> + Send + Sync>;

/// What the service's answer to a sign-in came to, once it has come.
type Outcome = Arc<Mutex<Option<Result<SignedIn, AuthError>>>>;

/// An account of the source: its client, and how its sign-in stands. A clone is another hand on the same account,
/// so that the account's client and a sign-in under way outlive the source they were made for when the
/// configuration changes and the source is made again.
#[derive(Clone)]
pub struct Account {
    client: Client,
    signing: Arc<Mutex<Signing>>,
}

impl Account {
    /// The account of this client. There is one for a client, as there is one client for an account.
    pub fn new(client: Client) -> Self {
        Self {
            client,
            signing: Arc::default(),
        }
    }

    /// A handle of the account's client.
    pub fn client(&self) -> Client {
        self.client.clone()
    }

    fn signing(&self) -> std::sync::MutexGuard<'_, Signing> {
        self.signing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl From<Client> for Account {
    fn from(client: Client) -> Self {
        Self::new(client)
    }
}

/// The sign-in of one account, from its beginning to its outcome.
#[derive(Default)]
struct Signing {
    /// The sign-in that was begun and waits for what the person brings back.
    pending: Option<Pending>,
    /// What was brought back and is being checked with the service, or was and has not been told yet. While
    /// there is one, no other is started for the account.
    check: Option<Check>,
    /// Who signed in, once the sign-in begun last was finished.
    done: Option<SignedIn>,
}

/// What was brought back for a sign-in, on its way to the service and back.
struct Check {
    /// The number of the sign-in it was brought back for.
    number: Option<u64>,
    input: String,
    outcome: Outcome,
}

/// Says that a check ended without an outcome, as when its thread stops half-way, so that the account does not
/// wait for ever.
struct Reports(Outcome);

impl Drop for Reports {
    fn drop(&mut self) {
        let mut outcome = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if outcome.is_none() {
            *outcome = Some(Err(AuthError::Failed(Error::Other(
                "the sign-in stopped before the service answered".into(),
            ))));
        }
    }
}

/// The source of a household's app and its accounts.
pub struct Accounts {
    /// Each account, by the key the configuration gives it, in the order of the keys.
    accounts: Vec<(AccountId, Account)>,
    /// The library of the default account.
    library: Spotify,
    random: Random,
}

impl core::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let accounts: Vec<&str> = self.keys().collect();
        write!(f, "Accounts {{ accounts: {accounts:?}, .. }}")
    }
}

impl Accounts {
    /// The source of these accounts, each a [`Client`] or an [`Account`] that was made of one before, of which
    /// `default` is the account of those whom nothing names one for. The service is asked on a thread of the
    /// source's own.
    pub fn new<A: Into<Account>>(
        accounts: Vec<(AccountId, A)>,
        default: &str,
        random: Random,
    ) -> Result<Self, String> {
        Self::with(accounts, default, random, Spotify::new)
    }

    /// As [`new`](Self::new), with the library made of the default account's client by `library`: for tests, which
    /// ask the service at once.
    pub fn with<A: Into<Account>>(
        accounts: Vec<(AccountId, A)>,
        default: &str,
        random: Random,
        library: impl FnOnce(Client) -> Spotify,
    ) -> Result<Self, String> {
        let mut accounts: Vec<(AccountId, Account)> = (accounts.into_iter())
            .map(|(key, account)| (key, account.into()))
            .collect();
        accounts.sort_by(|(one, _), (other, _)| one.cmp(other));
        if accounts.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("an account is named twice".into());
        }
        let Some((_, account)) = accounts.iter().find(|(account, _)| account == default) else {
            return Err(format!(
                "the default account '{default}' is none of the source's accounts"
            ));
        };
        Ok(Self {
            library: library(account.client()),
            accounts,
            random,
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
        self.accounts.iter().map(|(account, _)| account.as_str())
    }

    /// A handle of the client of an account; none for a key the source does not have.
    pub fn client(&self, account: &str) -> Option<Client> {
        self.account(account).map(|account| account.client())
    }

    /// An account by its key; none for a key the source does not have.
    fn account(&self, account: &str) -> Option<&Account> {
        (self.accounts.iter())
            .find(|(key, _)| key == account)
            .map(|(_, account)| account)
    }
}

impl Source for Accounts {
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Item>, Error> {
        Source::roots(&mut self.library, None)
    }

    fn get(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Item, Error> {
        self.library.get(id, None)
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.library.children(id, page, None)
    }

    fn forms(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.library.forms(id, None)
    }

    fn artwork(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Picture, Error> {
        self.library.artwork(id, None)
    }

    /// Whether each account is signed in, from the tokens that are kept: the service is not asked. An account whose
    /// kept tokens cannot be read is not signed in.
    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        Ok((self.accounts.iter())
            .map(|(account, known)| {
                let client = &known.client;
                let authorised = matches!(client.standing(), Ok(Some(_)));
                AccountState {
                    account: account.clone(),
                    authorised,
                    expires_at: client.ends().filter(|_| authorised),
                    expires_unknown: (client.day_unsure().filter(|_| authorised)),
                    not_kept: client.not_kept().filter(|_| authorised),
                }
            })
            .collect())
    }

    fn begin_auth(&mut self, account: AccountId) -> Result<AuthBegun, Error> {
        let known = self.account(&account).ok_or(Error::NotFound)?;
        let mut verifier = [0; pkce::VERIFIER_BYTES];
        let mut state = [0; pkce::STATE_BYTES];
        (self.random)(&mut verifier)
            .and_then(|()| (self.random)(&mut state))
            .map_err(|reason| Error::Other(format!("no random bytes for a sign-in: {reason}")))?;
        let mut signing = known.signing();
        // From here the client keeps nothing of a sign-in begun before, whether or not it is being checked.
        let pending = known.client.begin(&verifier, &state);
        let open = pending.address.clone();
        signing.pending = Some(pending);
        signing.done = None;
        Ok(AuthBegun {
            open,
            bring_back: BringBack::RedirectedAddress,
        })
    }

    fn continue_auth(&mut self, account: AccountId, input: String) -> Result<SignedIn, AuthError> {
        let Some(known) = self.account(&account) else {
            return Err(AuthError::Failed(Error::NotFound));
        };
        let mut signing = known.signing();
        // The account was signed in by the sign-in begun last: that stays the answer, whatever is brought now,
        // for as long as the account stands signed in. A sign-in the service has ended since is not one.
        if signing.done.is_some() && !matches!(known.client.standing(), Ok(Some(_))) {
            signing.done = None;
        }
        if let Some(done) = &signing.done {
            return Ok(done.clone());
        }
        if let Some(check) = &signing.check {
            let came = (check.outcome.lock())
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            // The service has not answered. Whatever is brought waits for that, so that one thread asks for an
            // account at a time: it is brought again, as the same input is.
            let Some(outcome) = came else {
                return Err(AuthError::Failed(Error::Timeout));
            };
            let check = signing.check.take().expect("it was there");
            let current =
                (signing.pending.as_ref()).is_some_and(|pending| pending.number == check.number);
            // The outcome of a sign-in that was begun again since is nobody's: the client kept nothing of it.
            if current {
                match outcome {
                    Ok(signed_in) => {
                        signing.pending = None;
                        signing.done = Some(signed_in.clone());
                        return Ok(signed_in);
                    }
                    // The service ended the sign-in, whatever is brought now.
                    Err(refused @ AuthError::Refused(_)) => {
                        signing.pending = None;
                        return Err(refused);
                    }
                    // After any other failure the sign-in still waits: the service may not have seen the code.
                    Err(failed) if check.input == input => return Err(failed),
                    Err(_) => {}
                }
            }
        }
        let Some(pending) = signing.pending.clone() else {
            return Err(AuthError::NotBegun);
        };
        // What was brought back is read first, which asks nobody.
        if let Err(not) = pending.code(&input) {
            let error = not_a_code(not);
            if matches!(error, AuthError::Refused(_)) {
                signing.pending = None;
            }
            return Err(error);
        }
        let outcome = Outcome::default();
        let came = Reports(outcome.clone());
        let (mut client, pasted) = (known.client(), input.clone());
        let number = pending.number;
        let started = std::thread::Builder::new()
            .name("jukelet-spotify-sign-in".into())
            .spawn(move || {
                let finished = match client.finish(&pending, &pasted) {
                    Ok(signed_in) => Ok(SignedIn {
                        who: (signed_in.who.ok()).map(|me| me.name.unwrap_or(me.account)),
                    }),
                    Err(failure) => Err(failed(failure)),
                };
                *came.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(finished);
            });
        if started.is_err() {
            return Err(AuthError::Failed(Error::Other(
                "no thread to ask the service".into(),
            )));
        }
        signing.check = Some(Check {
            number,
            input,
            outcome,
        });
        Err(AuthError::Failed(Error::Timeout))
    }

    /// The tokens are forgotten and a sign-in under way is over. The service keeps the listener's agreement, which
    /// is taken back in the account's settings there.
    fn end_auth(&mut self, account: AccountId) -> Result<(), Error> {
        let known = self.account(&account).ok_or(Error::NotFound)?;
        let mut signing = known.signing();
        signing.pending = None;
        signing.done = None;
        known.client().forget().map_err(Error::from)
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
