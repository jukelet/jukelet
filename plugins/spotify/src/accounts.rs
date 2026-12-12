//! The source of a household's app with the accounts its configuration names (F-SRC-10).
//!
//! Every account has a client and a library of its own, and the clients share the app's count of requests. A call
//! names the account it is made for (contract 0.11), and is answered from that account's library, with that
//! account's tokens: its shelves, and the service's items as the service gives them to it. A call for an account
//! that is not signed in, or that the source does not have, is answered `authorisation-needed` without asking the
//! service. A call that names no account is answered for the default account; the host names none only for a
//! source without accounts, which this one never is.
//!
//! What a library remembers of the service's answers is its account's own: nothing learnt with one account's
//! tokens is said to another. Each library asks on a thread of its own, started with its first question.
//!
//! A sign-in goes through the source (contract 0.10). It is begun without the service: the source makes the address
//! a person opens, with random bytes of the host's for the proof key and the state the host gives (contract 0.18).
//! It is finished with what the person brings back, the address their browser was sent to, or the fields of its query
//! alone as a page hands them on, either with that state. What is brought back is read at once; the service is then
//! asked on a thread of its own, and the call is answered `timeout` until it has answered. There is one such thread
//! for an account at a time. A sign-in begun again takes the place of the one before: what the service gives for the
//! earlier one is not kept, even if it was being asked. Once an account is signed in, that is the answer to whatever
//! is brought back for it, until a sign-in is begun again, so that an answer lost on its way is not a failure.

use crate::Spotify;
use crate::client::{Client, Failure};
use crate::pkce;
use crate::sign_in::{NotACode, Pending};
use jukelet_plugin_api::source::{AccountState, AuthBegun, AuthError, BringBack, SignedIn, Source};
use jukelet_plugin_api::tree_provider::{Node, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    AccountId, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture, PlayableForm,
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
    /// The library of each account, in the order of the accounts.
    libraries: Vec<Spotify>,
    /// The account of a call that names none.
    default: AccountId,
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

    /// As [`new`](Self::new), with the library of each account made of its client by `library`: for tests, which
    /// ask the service at once.
    pub fn with<A: Into<Account>>(
        accounts: Vec<(AccountId, A)>,
        default: &str,
        random: Random,
        library: impl Fn(Client) -> Spotify,
    ) -> Result<Self, String> {
        let mut accounts: Vec<(AccountId, Account)> = (accounts.into_iter())
            .map(|(key, account)| (key, account.into()))
            .collect();
        accounts.sort_by(|(one, _), (other, _)| one.cmp(other));
        if accounts.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("an account is named twice".into());
        }
        if !accounts.iter().any(|(account, _)| account == default) {
            return Err(format!(
                "the default account '{default}' is none of the source's accounts"
            ));
        }
        Ok(Self {
            libraries: (accounts.iter().enumerate())
                .map(|(number, (_, account))| library(account.client()).numbered(number))
                .collect(),
            accounts,
            default: default.to_owned(),
            random,
        })
    }

    /// Shows the shelf of audiobooks among the roots of every account (D177).
    #[must_use]
    pub fn with_audiobooks(mut self, audiobooks: bool) -> Self {
        self.libraries = (self.libraries.into_iter())
            .map(|library| library.with_audiobooks(audiobooks))
            .collect();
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

    /// The library a call is answered from: that of the account it names, or of the default account when it names
    /// none. An account that the source does not have, or that is not signed in by the tokens that are kept, needs
    /// a sign-in; the service is not asked. Where the tokens are kept could not be asked: that is said as what it
    /// is, a failure of the node's and no reason to sign in again.
    fn library(&mut self, account: Option<AccountId>) -> Result<&mut Spotify, Error> {
        let account = account.as_deref().unwrap_or(&self.default);
        let at = (self.accounts.iter())
            .position(|(key, _)| key == account)
            .ok_or(Error::AuthorisationNeeded)?;
        match self.accounts[at].1.client.standing() {
            Ok(Some(_)) => Ok(&mut self.libraries[at]),
            Err(Failure::Store(_)) => Err(not_read(account)),
            Ok(None) | Err(_) => Err(Error::AuthorisationNeeded),
        }
    }
}

impl Source for Accounts {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Item>, Error> {
        Source::roots(self.library(account)?, None)
    }

    fn get(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Item, Error> {
        self.library(account)?.get(id, None)
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.library(account)?.children(id, page, None)
    }

    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.library(account)?.forms(id, None)
    }

    fn artwork(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Picture, Error> {
        self.library(account)?.artwork(id, None)
    }

    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.library(account)?.search(query, kinds, page, None)
    }

    /// Marks the item at the account the call names, with that account's tokens.
    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<AccountId>,
    ) -> Result<(), Error> {
        self.library(account)?.set_favourite(id, favourite, None)
    }

    /// Whether each account is signed in, from the tokens that are kept: the service is not asked. An account whose
    /// kept tokens are not tokens is not signed in. Where the tokens are kept could not be asked: then the source
    /// cannot say, and says why, so that the host goes on with what it was last told and no account is taken for
    /// signed out.
    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        (self.accounts.iter())
            .map(|(account, known)| {
                let client = &known.client;
                let authorised = match client.standing() {
                    Ok(standing) => standing.is_some(),
                    Err(Failure::Store(_)) => return Err(not_read(account)),
                    Err(_) => false,
                };
                Ok(AccountState {
                    account: account.clone(),
                    authorised,
                    expires_at: client.ends().filter(|_| authorised),
                    expires_unknown: (client.day_unsure().filter(|_| authorised)),
                    not_kept: client.not_kept().filter(|_| authorised),
                })
            })
            .collect()
    }

    /// The redirect address of the household's app, which every account of the source signs in with.
    fn redirect_address(&mut self) -> Result<Option<String>, Error> {
        Ok((self.accounts.first()).map(|(_, known)| known.client.app().redirect.clone()))
    }

    fn begin_auth(&mut self, account: AccountId, state: String) -> Result<AuthBegun, Error> {
        let known = self.account(&account).ok_or(Error::NotFound)?;
        if !jukelet_plugin_api::sign_in::valid_state(&state) {
            return Err(Error::Other(
                "the host gave a sign-in a state it may not give".into(),
            ));
        }
        let mut verifier = [0; pkce::VERIFIER_BYTES];
        (self.random)(&mut verifier)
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
        Some(self)
    }
}

/// The tree of the account a call names: its shelves and what is on them.
impl TreeProvider for Accounts {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Node>, Error> {
        TreeProvider::roots(self.library(account)?, None)
    }

    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<NodePage, Error> {
        self.library(account)?.child_nodes(key, page, None)
    }

    fn entries(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.library(account)?.entries(key, page, None)
    }

    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        (self.library(account)?).entries_by_prefix(key, prefix, page, None)
    }
}

/// That the tokens of an account could not be asked for where they are kept. The store's own words stay behind:
/// they may name where on the node it keeps things, and an error of a call is shown to whoever asked.
fn not_read(account: &str) -> Error {
    Error::Other(format!(
        "what is kept of the sign-in of the account '{account}' could not be read"
    ))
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
        NotACode::CodeAlone => {
            "a code alone is not taken, as it does not say which sign-in it answers; copy the whole address, which \
             has the sign-in's state in it"
        }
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
            "the service refuses the account, which is neither the app's owner nor on the list of the app's \
             users; the sign-in is kept and holds once the account is on it: {said}"
        )),
        Failure::SignInNeeded(_) => {
            AuthError::Refused("the service took the sign-in back at once".into())
        }
        other => AuthError::Failed(other.into()),
    }
}
