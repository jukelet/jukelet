//! The source of a household's app with the accounts its configuration names (F-SRC-10).
//!
//! Every account has a client of its own, and the clients share the app's count of requests. The contract's calls
//! name no account yet (contract 0.9), so the library and the items are those of the default account, whoever
//! listens: with one account that is the account, and with several nothing is shown as another account's that is
//! not, since nothing of another account is shown. The other accounts are signed in, kept and said to the host all
//! the same, so that a call can be answered for them when the contract names the account of a call.

use crate::Spotify;
use crate::client::Client;
use jukelet_plugin_api::source::{AccountState, Source};
use jukelet_plugin_api::tree_provider::TreeProvider;
use jukelet_plugin_api::types::{
    AccountId, Error, ExternalId, Item, ItemPage, Page, Picture, PlayableForm,
};

/// The source of a household's app and its accounts.
#[derive(Debug)]
pub struct Accounts {
    /// The client of each account, by the key the configuration gives the account, in the order of the keys.
    clients: Vec<(AccountId, Client)>,
    /// The library of the default account.
    library: Spotify,
}

impl Accounts {
    /// The source of these accounts, each with its client, of which `default` is the account of those whom nothing
    /// names one for. The service is asked on a thread of the source's own.
    pub fn new(clients: Vec<(AccountId, Client)>, default: &str) -> Result<Self, String> {
        Self::with(clients, default, Spotify::new)
    }

    /// As [`new`](Self::new), with the library made of the default account's client by `library`: for tests, which
    /// ask the service at once.
    pub fn with(
        mut clients: Vec<(AccountId, Client)>,
        default: &str,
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
            .map(|(account, client)| AccountState {
                account: account.clone(),
                authorised: matches!(client.standing(), Ok(Some(_))),
            })
            .collect())
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        self.library.tree()
    }
}
