//! The Spotify source: the sign-in of an account, the client of the service's Web API, and the account's library
//! (rows B2 and C1 of the plan of milestone 0.4; F-SRC-9, R-01). Search and playback come with later rows.
//!
//! Every household registers an app of its own with the service, in development mode, and signs its accounts in to
//! that app (`docs/risks.md`, R-01). This crate makes no connection of its own (A-6): the host gives it a function
//! that sends a request with the node's client ([`http::Exchange`]), the time ([`client::Clock`]), random bytes for
//! a sign-in, and a place to keep tokens ([`tokens::TokenStore`]).
//!
//! - [`pkce`]: the proof key of a sign-in.
//! - [`sign_in`]: the app, the address a listener opens, and the code in what the listener brings back.
//! - [`tokens`]: the tokens of an account, the day its sign-in ends, and the port they are kept behind.
//! - [`limits`]: the wait the service asked for and the count of requests, which the accounts of one app share.
//! - [`client`]: the client of one account, which renews its tokens and reads the service's refusals.
//! - [`library`]: the account's library and the service's items, as the contract describes items.
//!
//! The source asks the service on threads of its own (ADR 0031), so that the node never waits for it: a question
//! whose answer has not come yet is answered `timeout`, and asked again by the host a moment later, when the answer
//! is there. What the service said of an item is remembered in memory for [`library::REMEMBERED`] seconds, so that
//! a list and the items in it are asked for once and described alike.
//!
//! The source offers its library as a tree too (ADR 0032): a node for each shelf, whose entries are the shelf's
//! items. It does not search yet.

pub mod client;
pub mod http;
pub mod library;
pub mod limits;
pub mod pkce;
pub mod sign_in;
pub mod tokens;

use client::{Client, Clock};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::{Node, NodeKind, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    Error, ExternalId, Item, ItemPage, Page, Picture, PlayableForm, ServiceUri,
};
use library::{Library, REMEMBERED, Shelf};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

/// How many items and how many pages the source remembers at most; beyond that what is no longer fresh is
/// dropped, and then all of it.
const ITEMS_REMEMBERED: usize = 4000;
const PAGES_REMEMBERED: usize = 400;

/// How the service is asked.
#[derive(Debug, Clone, Copy)]
enum Asking {
    Background,
    AtOnce,
}

/// A question the source has for the service.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Question {
    Item(ExternalId),
    Children(ExternalId, Option<String>, u32),
}

/// What was asked and what came of it.
#[derive(Default)]
struct Answers {
    /// The questions that are being asked.
    asked: HashSet<Question>,
    /// The questions that failed, each said once to who asks next; the question is then asked again.
    failed: HashMap<Question, Error>,
    /// The items the service described, with the time it did.
    items: HashMap<ExternalId, (u64, Item)>,
    /// The pages it listed, with the time it did.
    pages: HashMap<Question, (u64, ItemPage)>,
}

impl Answers {
    fn remember(&mut self, now: u64, question: Question, answer: Answer) {
        let fresh = |asked: u64| now.saturating_sub(asked) < REMEMBERED;
        if self.items.len() >= ITEMS_REMEMBERED {
            self.items.retain(|_, (asked, _)| fresh(*asked));
            if self.items.len() >= ITEMS_REMEMBERED {
                self.items.clear();
            }
        }
        if self.pages.len() >= PAGES_REMEMBERED {
            self.pages.retain(|_, (asked, _)| fresh(*asked));
            if self.pages.len() >= PAGES_REMEMBERED {
                self.pages.clear();
            }
        }
        match answer {
            Answer::Item(item) => {
                self.items.insert(item.external.clone(), (now, item));
            }
            Answer::Page(mut page) => {
                // An item that is remembered stays as it was described first, so that it is the same wherever
                // it is listed while it is remembered.
                for item in &mut page.items {
                    match self.items.get(&item.external) {
                        Some((asked, known)) if fresh(*asked) => *item = known.clone(),
                        _ => {
                            (self.items).insert(item.external.clone(), (now, item.clone()));
                        }
                    }
                }
                self.pages.insert(question, (now, page));
            }
        }
    }
}

enum Answer {
    Item(Item),
    Page(ItemPage),
}

/// The source of one account.
pub struct Spotify {
    library: Arc<Mutex<Library>>,
    answers: Arc<Mutex<Answers>>,
    clock: Clock,
    asking: Asking,
    /// Whether the shelf of audiobooks is among the roots.
    audiobooks: bool,
}

impl core::fmt::Debug for Spotify {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Spotify {{ asking: {:?}, .. }}", self.asking)
    }
}

impl Spotify {
    /// The source of the account `client` is for. The service is asked on threads of the source's own.
    pub fn new(client: Client) -> Self {
        Self::asking(client, Asking::Background)
    }

    /// As [`new`](Self::new), with the service asked at once, on the caller's thread: for tests.
    pub fn answering_at_once(client: Client) -> Self {
        Self::asking(client, Asking::AtOnce)
    }

    fn asking(client: Client, asking: Asking) -> Self {
        Self {
            clock: client.clock(),
            library: Arc::new(Mutex::new(Library::new(client))),
            answers: Arc::default(),
            asking,
            audiobooks: false,
        }
    }

    /// Shows the shelf of audiobooks among the roots. The service has audiobooks in a few markets only and does
    /// not tell an app which market an account is in, so the household says whether its account has them.
    #[must_use]
    pub fn with_audiobooks(mut self, audiobooks: bool) -> Self {
        self.audiobooks = audiobooks;
        self
    }

    /// Does something with the account's client while no question is being asked with it, as finishing a
    /// sign-in. It waits for a request that is under way.
    pub fn with_client<T>(&mut self, act: impl FnOnce(&mut Client) -> T) -> T {
        let mut library = self.library.lock().unwrap_or_else(PoisonError::into_inner);
        act(library.client())
    }

    /// Forgets what the service said, so that everything is asked for again: after a sign-in, which may be of
    /// another account.
    pub fn forget_answers(&mut self) {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.failed.clear();
        answers.items.clear();
        answers.pages.clear();
    }

    fn shelves(&self) -> impl Iterator<Item = Shelf> + '_ {
        (Shelf::ALL.into_iter()).filter(|shelf| self.audiobooks || *shelf != Shelf::Audiobooks)
    }

    fn shelf(&self, id: &str) -> Option<Shelf> {
        Shelf::of(id).filter(|shelf| self.shelves().any(|shown| shown == *shelf))
    }

    /// What is remembered for a question, if it is fresh, or the failure it met last.
    fn remembered(&self, question: &Question) -> Option<Result<Answer, Error>> {
        let now = (self.clock)();
        let fresh = |asked: u64| now.saturating_sub(asked) < REMEMBERED;
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        let known = match question {
            Question::Item(id) => (answers.items.get(id))
                .filter(|(asked, _)| fresh(*asked))
                .map(|(_, item)| Answer::Item(item.clone())),
            question => (answers.pages.get(question))
                .filter(|(asked, _)| fresh(*asked))
                .map(|(_, page)| Answer::Page(page.clone())),
        };
        known
            .map(Ok)
            .or_else(|| answers.failed.remove(question).map(Err))
    }

    /// The answer to a question, if it has come; else the question is asked, once, and the answer is `timeout`
    /// until it comes.
    fn answer(&mut self, question: Question) -> Result<Answer, Error> {
        if let Some(answer) = self.remembered(&question) {
            return answer;
        }
        self.ask(question.clone())?;
        // Not come yet: the host asks again in a moment, without taking it for a failure.
        self.remembered(&question).unwrap_or(Err(Error::Timeout))
    }

    /// Asks a question, unless it is being asked already, on a thread of its own or at once.
    fn ask(&mut self, question: Question) -> Result<(), Error> {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        if !answers.asked.insert(question.clone()) {
            return Ok(());
        }
        drop(answers);
        let (library, answers, clock) = (
            self.library.clone(),
            self.answers.clone(),
            self.clock.clone(),
        );
        let asked = question.clone();
        let job = move || {
            // A request that panics is a failed one, so that the question is not left asked for ever.
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut library = library.lock().unwrap_or_else(PoisonError::into_inner);
                match &question {
                    Question::Item(id) => library.item(id).map(Answer::Item),
                    Question::Children(id, cursor, limit) => library
                        .children(id, cursor.as_deref(), *limit)
                        .map(Answer::Page),
                }
            }))
            .unwrap_or_else(|_| Err(Error::Other("a request of the service failed".into())));
            let mut answers = answers.lock().unwrap_or_else(PoisonError::into_inner);
            answers.asked.remove(&question);
            match answer {
                Ok(answer) => answers.remember(clock(), question, answer),
                Err(error) => {
                    answers.failed.insert(question, error);
                }
            }
        };
        match self.asking {
            Asking::AtOnce => job(),
            Asking::Background => {
                let spawned = std::thread::Builder::new()
                    .name("jukelet-spotify".into())
                    .spawn(job);
                if let Err(error) = spawned {
                    let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
                    answers.asked.remove(&asked);
                    return Err(Error::Other(format!(
                        "no thread to ask the service: {error}"
                    )));
                }
            }
        }
        Ok(())
    }

    fn item(&mut self, id: ExternalId) -> Result<Item, Error> {
        if let Some(shelf) = Shelf::of(&id) {
            return match self.shelf(&id) {
                Some(_) => Ok(shelf.item()),
                None => Err(Error::NotFound),
            };
        }
        match self.answer(Question::Item(id))? {
            Answer::Item(item) => Ok(item),
            Answer::Page(_) => Err(Error::Other("an item was asked for".into())),
        }
    }
}

impl Source for Spotify {
    fn roots(&mut self) -> Result<Vec<Item>, Error> {
        Ok(self.shelves().map(Shelf::item).collect())
    }

    fn get(&mut self, id: ExternalId) -> Result<Item, Error> {
        self.item(id)
    }

    fn children(&mut self, id: ExternalId, page: Page) -> Result<ItemPage, Error> {
        if Shelf::of(&id).is_some() && self.shelf(&id).is_none() {
            return Err(Error::NotFound);
        }
        // What is played holds nothing; it is asked for itself, so that one the service does not have is said so,
        // and one that is remembered asks nothing.
        if library::holds_nothing(&id) {
            return self.item(id).map(|_| ItemPage {
                items: Vec::new(),
                next: None,
            });
        }
        match self.answer(Question::Children(id, page.cursor, page.limit))? {
            Answer::Page(page) => Ok(page),
            Answer::Item(_) => Err(Error::Other("a page was asked for".into())),
        }
    }

    /// A track, an episode and a chapter are played by the service's URI for them, which is the identifier.
    fn forms(&mut self, id: ExternalId) -> Result<Vec<PlayableForm>, Error> {
        let item = self.item(id)?;
        Ok(match item.playable {
            true => vec![PlayableForm::ServiceUri(ServiceUri {
                service: library::SERVICE.into(),
                uri: item.external,
            })],
            false => Vec::new(),
        })
    }

    /// Every picture is at an address of the service, which the host fetches; the source hands none over.
    fn artwork(&mut self, _id: ExternalId) -> Result<Picture, Error> {
        Err(Error::NotFound)
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}

impl TreeProvider for Spotify {
    fn roots(&mut self) -> Result<Vec<Node>, Error> {
        Ok(self
            .shelves()
            .map(|shelf| Node {
                key: shelf.id().to_owned(),
                name: shelf.name().to_owned(),
                icon: None,
                kind: NodeKind::Listing,
                explicit: None,
            })
            .collect())
    }

    fn child_nodes(&mut self, key: String, _page: Page) -> Result<NodePage, Error> {
        self.shelf(&key).ok_or(Error::NotFound)?;
        Ok(NodePage {
            nodes: Vec::new(),
            next: None,
        })
    }

    fn entries(&mut self, key: String, page: Page) -> Result<ItemPage, Error> {
        self.shelf(&key).ok_or(Error::NotFound)?;
        Source::children(self, key, page)
    }

    /// The source does not search its shelves: the core filters the entries it has listed.
    fn entries_by_prefix(
        &mut self,
        key: String,
        _prefix: String,
        _page: Page,
    ) -> Result<ItemPage, Error> {
        self.shelf(&key).ok_or(Error::NotFound)?;
        Err(Error::NotSupported)
    }
}
