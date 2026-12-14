//! The Spotify source and output: the sign-in of an account, the client of the service's Web API, the account's
//! library (rows B2, C1 and C2 of the plan of milestone 0.4; F-SRC-1, F-SRC-9, R-01): its library, a search of the
//! service's catalogue, and favourites marked at the account; and the Connect devices the accounts see (row D3).
//!
//! Every household registers an app of its own with the service, in development mode, and signs its accounts in to
//! that app (`docs/risks.md`, R-01). This crate makes no connection of its own (A-6): the host gives it a function
//! that sends a request with the node's client ([`http::Exchange`]), the time ([`client::Clock`]), random bytes for
//! a sign-in, and a place to keep tokens ([`tokens::TokenStore`]).
//!
//! The service's Developer Policy and Developer Terms bind the household's app, and some of their clauses meet what a
//! jukebox does: no product integrated with streams or content of another service (policy III.5), people known or
//! suspected to be children blocked (III.8), the licence only "on Approved Devices" (terms II.1, III.1.a), besides
//! the clauses on overlap, alarms, voice, artwork and caching that the content-policy flags of the items carry
//! (ADR 0015). `docs/risks.md`, R-03, lists them with the day they were read. The project keeps this plugin in its
//! repository; `jukeletd` links it through its feature `spotify`, so that a build may leave it out, and whether the
//! project's own builds carry it is decided at the first release (D168 of `docs/plan-0.4.md`).
//!
//! - [`pkce`]: the proof key of a sign-in.
//! - [`sign_in`]: the app, the address a listener opens, and the code in what the listener brings back.
//! - [`tokens`]: the tokens of an account, the day its sign-in ends, and the port they are kept behind.
//! - [`limits`]: the wait the service asked for and the count of requests, which the accounts of one app share.
//! - [`client`]: the client of one account, which renews its tokens and reads the service's refusals.
//! - [`library`]: the account's library and the service's items, as the contract describes items.
//! - [`connect`]: the output `spotify-connect`, the Spotify Connect devices the accounts see (row D3).
//!
//! The source asks the service on a thread of its own (ADR 0031), so that the node never waits for it: a question
//! whose answer has not come yet is answered `timeout`, and asked again by the host a moment later, when the answer
//! is there. One worker asks the questions in the order they came, so the service is asked one thing at a time for
//! an account, and the worker ends with the source, after the request that is under way. A sign-in does not wait for the worker: it has a handle of the
//! client of its own ([`Spotify::with_client`]). What the service said of an item is remembered in memory for
//! [`library::REMEMBERED`] seconds, so that a list and the items in it are asked for once and described alike, and
//! is dropped when the account may have changed: at a sign-in, and when tokens are forgotten. A [`Spotify`] is the
//! library of one account and ignores the account a call names; [`accounts::Accounts`] has one for each account of
//! a household and answers a call from the library of the account it names (contract 0.11).
//!
//! The source offers its library as a tree too (ADR 0032): a node for each shelf, whose entries are the shelf's
//! items. It does not search a shelf, which the service cannot; it searches the service's catalogue (contract 0.13),
//! ten results a request, with each page remembered as a list is. A favourite is marked through the worker too, and
//! what the shelves listed is asked for again after a mark, as it may have changed.

pub mod accounts;
pub mod client;
pub mod connect;
pub mod http;
pub mod library;
pub mod limits;
#[cfg(feature = "test-support")]
pub mod made_up;
pub mod pkce;
pub mod settings;
pub mod sign_in;
pub mod tokens;

use client::{Client, Clock};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::{Node, NodeKind, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    AccountId, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture, PlayableForm, ServiceUri,
};
use library::{Library, REMEMBERED, Shelf};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// How many items and how many pages the source remembers at most; beyond that what is no longer fresh is
/// dropped, and then all of it.
const ITEMS_REMEMBERED: usize = 4000;

/// How long the description of an item asked for by itself is remembered, in seconds: what the service says of an
/// item seldom changes, and the host asks for an item it shows again only once the day of its `cache-for` is over
/// (D230), so that this memory serves what asks for an item meanwhile, as a press that looks up how to play it.
pub const DESCRIBED: u64 = 60 * 60;
const PAGES_REMEMBERED: usize = 400;

/// For how many seconds a failure is kept for who asks next, and how many are kept. A failure is said once: it is
/// kept only so that the question that waited for the answer hears it, and an old one says nothing of now.
const FAILURE_KEPT: u64 = 60;
const FAILURES_KEPT: usize = 200;

/// How many questions of one class ([`Question::class`]) wait for the worker at most. One more is answered
/// `timeout` without being taken, and is taken when the host asks it again and there is room: the descriptions the
/// host asks for by itself never take the room of a list a press opens.
pub const QUESTIONS_WAITING: usize = 32;

/// How long the worker waits at most before it looks again whether the plugin's own count has room for a question
/// it held back, if no other question comes meanwhile. The count has room at the turn of a second of its clock, and
/// the host hears of an answer only when it asks again: a short look asks the question soon after the room comes. A
/// look that finds no room sends nothing and reads nothing from the store of tokens.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_millis(250);

/// How the service is asked.
#[derive(Debug, Clone, Copy)]
enum Asking {
    Background,
    AtOnce,
}

/// A question the source has for the service.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Question {
    /// The description of an item, and who it is for.
    Item(ExternalId, For),
    Children(ExternalId, Option<String>, u32),
    /// A page of a search: the query as it is asked, the kinds, the cursor and the limit.
    Search(String, Vec<ItemKind>, Option<String>, u32),
    /// A mark of an item as a favourite, or its taking away.
    Favourite(ExternalId, bool),
}

/// Who the description of an item is asked for: the class of its question follows who asks, not what is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum For {
    /// What is played: the forms of an item a press plays.
    Playing,
    /// A press: what a track or an episode holds, which is asked for itself.
    Press,
    /// The host, which asks by itself for the items it places, to draw and refresh their tiles.
    Description,
}

impl Question {
    /// The class of the question, the most urgent first: a mark, which someone pressed; a list or a search, which a
    /// press or a screen waits for; and the description of an item, which the host asks for by itself to draw and
    /// refresh its tiles (D176). The worker asks the questions of a class in the order they came, and those of a more
    /// urgent class first.
    fn class(&self) -> usize {
        match self {
            Question::Favourite(..) | Question::Item(_, For::Playing) => 0,
            Question::Children(..) | Question::Search(..) | Question::Item(_, For::Press) => 1,
            Question::Item(_, For::Description) => 2,
        }
    }

    /// What the requests of the question are for.
    fn urgency(&self) -> limits::Urgency {
        match self.class() {
            0 => limits::Urgency::Playback,
            1 => limits::Urgency::Exploration,
            _ => limits::Urgency::Background,
        }
    }
}

/// The questions that wait for the worker, by class, and whether the source that asks them is gone.
#[derive(Default)]
struct Waiting {
    classes: [std::collections::VecDeque<(Question, u64)>; 3],
    dropped: bool,
}

/// The questions shared between the source and its worker, and the signal that one came.
#[derive(Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    came: std::sync::Condvar,
}

impl Queue {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lines a question up behind those of its class, or ahead of them for one held back.
    fn push(&self, question: Question, generation: u64, ahead: bool) {
        let mut waiting = self.waiting();
        let class = &mut waiting.classes[question.class()];
        match ahead {
            true => class.push_front((question, generation)),
            false => class.push_back((question, generation)),
        }
        self.came.notify_all();
    }

    /// The most urgent question that waits, as soon as there is one; `None` once the source is gone.
    fn next(&self) -> Option<(Question, u64)> {
        let mut waiting = self.waiting();
        loop {
            if waiting.dropped {
                return None;
            }
            if let Some(question) = (waiting.classes.iter_mut()).find_map(|class| class.pop_front())
            {
                return Some(question);
            }
            waiting = (self.came.wait(waiting)).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Waits until a question comes, the source is gone, or `longest` has passed; not at all while a question more
    /// urgent than those of `class` waits.
    fn rest(&self, longest: std::time::Duration, class: usize) {
        let waiting = self.waiting();
        let urgent = waiting.classes[..class]
            .iter()
            .any(|class| !class.is_empty());
        if !waiting.dropped && !urgent {
            let _ = self.came.wait_timeout(waiting, longest);
        }
    }

    fn drop_all(&self) {
        let mut waiting = self.waiting();
        waiting.dropped = true;
        waiting.classes = Default::default();
        self.came.notify_all();
    }
}

enum Answer {
    Item(Item),
    Page(ItemPage),
    /// The service did what it was asked.
    Done,
}

/// What was asked and what came of it, for the account as it is under one generation of its client.
#[derive(Default)]
struct Answers {
    generation: u64,
    /// The questions that wait for the worker or are being asked.
    asked: HashSet<Question>,
    /// The questions that failed, with the time: each is said once to who asks next, and asked again then.
    failed: HashMap<Question, (u64, Error)>,
    /// The items the service described, with the time it did and for how many seconds from then each is
    /// remembered: a description asked for by itself for longer than an item a page listed.
    items: HashMap<ExternalId, (u64, u64, Item)>,
    /// The pages it listed, with the time it did.
    pages: HashMap<Question, (u64, ItemPage)>,
    /// The marks the service made, with the time: each is said once to who asks next, as a failure is.
    done: HashMap<Question, u64>,
    /// The number of the last mark asked for each item, and of the mark each question in flight asked: an answer
    /// to a mark is said only while no later mark of the same item was asked, so that an answer that came after the
    /// caller moved on is never said for a mark asked again. An item's numbers go once its latest mark was answered
    /// and said; what stays is one of each for an item whose answer nobody asked for again, until the account
    /// changes.
    marked: u64,
    latest: HashMap<ExternalId, u64>,
    numbers: HashMap<Question, u64>,
}

impl Answers {
    /// Drops everything if the account may have changed since it was learnt.
    fn of(&mut self, generation: u64) {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Self::default()
            };
        }
    }

    /// What is remembered for a question, if it is fresh, or the failure it met a moment ago.
    fn known(&mut self, now: u64, question: &Question) -> Option<Result<Answer, Error>> {
        if let Question::Favourite(id, _) = question
            && self.numbers.get(question)
                != self
                    .latest
                    .get(id)
                    .filter(|_| !self.asked.contains(question))
        {
            // Not answered, or answered for a mark that a later one of the item followed.
            self.done.remove(question);
            self.failed.remove(question);
            return None;
        }
        let fresh = |asked: u64| now.saturating_sub(asked) < REMEMBERED;
        let known = match question {
            Question::Item(id, _) => (self.items.get(id))
                .filter(|(asked, life, _)| now.saturating_sub(*asked) < *life)
                .map(|(_, _, item)| Answer::Item(item.clone())),
            Question::Favourite(..) => (self.done.remove(question))
                .filter(|done| now.saturating_sub(*done) < FAILURE_KEPT)
                .map(|_| Answer::Done),
            question => (self.pages.get(question))
                .filter(|(asked, _)| fresh(*asked))
                .map(|(_, page)| Answer::Page(page.clone())),
        };
        let said = known.map(Ok).or_else(|| {
            let (failed, error) = self.failed.remove(question)?;
            (now.saturating_sub(failed) < FAILURE_KEPT).then_some(Err(error))
        });
        if let (Some(_), Question::Favourite(id, favourite)) = (&said, question) {
            // The item's latest mark is answered and said: its numbers are not needed any more, and nor is what
            // came of a mark before it, which nobody is to hear.
            let other = Question::Favourite(id.clone(), !favourite);
            self.done.remove(&other);
            self.failed.remove(&other);
            self.latest.remove(id);
            self.numbers.remove(question);
        }
        said
    }

    /// Numbers a mark asked for now as the item's latest: what came of any before it is not said any more.
    fn number(&mut self, question: &Question) {
        if let Question::Favourite(id, favourite) = question {
            self.marked += 1;
            self.latest.insert(id.clone(), self.marked);
            self.numbers.insert(question.clone(), self.marked);
            self.numbers
                .remove(&Question::Favourite(id.clone(), !favourite));
        }
    }

    fn fail(&mut self, now: u64, question: Question, error: Error) {
        (self.failed).retain(|_, (failed, _)| now.saturating_sub(*failed) < FAILURE_KEPT);
        if self.failed.len() >= FAILURES_KEPT {
            self.failed.clear();
        }
        self.failed.insert(question, (now, error));
    }

    fn remember(&mut self, now: u64, question: Question, answer: Answer) {
        let fresh = |asked: u64| now.saturating_sub(asked) < REMEMBERED;
        if self.items.len() >= ITEMS_REMEMBERED {
            (self.items).retain(|_, (asked, life, _)| now.saturating_sub(*asked) < *life);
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
            Answer::Done => {
                (self.done).retain(|_, done| now.saturating_sub(*done) < FAILURE_KEPT);
                if self.done.len() >= FAILURES_KEPT {
                    self.done.clear();
                }
                self.done.insert(question, now);
                // What the shelves of the library listed may have changed with the mark.
                (self.pages).retain(|asked, _| {
                    !matches!(asked, Question::Children(id, ..) if Shelf::of(id).is_some())
                });
            }
            Answer::Item(item) => {
                self.items
                    .insert(item.external.clone(), (now, DESCRIBED, item));
            }
            Answer::Page(mut page) => {
                // An item that is remembered stays as it was described first, so that it is the same wherever
                // it is listed while it is remembered.
                for item in &mut page.items {
                    let id = &item.external;
                    match self.items.get(id) {
                        Some((asked, life, known)) if now.saturating_sub(*asked) < *life => {
                            *item = known.clone()
                        }
                        _ => {
                            let remembered = (now, REMEMBERED, item.clone());
                            (self.items).insert(item.external.clone(), remembered);
                        }
                    }
                }
                self.pages.insert(question, (now, page));
            }
        }
    }
}

/// What the source and its worker share.
#[derive(Clone)]
struct Shared {
    /// The reader of the library. Only the one that asks locks it, the worker or, at once, the caller: nothing
    /// else waits for it, a sign-in least of all.
    library: Arc<Mutex<Library>>,
    answers: Arc<Mutex<Answers>>,
    clock: Clock,
    /// A handle of the account's client, for its generation.
    client: Client,
    /// The times the source was told to forget what it knows.
    resets: Arc<AtomicU64>,
    /// Whether an album the service finds may be an audiobook (D177).
    audiobooks: bool,
}

impl Shared {
    fn answers(&self) -> MutexGuard<'_, Answers> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A number that changes whenever what the source knows may no longer be true of the account.
    fn generation(&self) -> u64 {
        (self.client.generation()).wrapping_add(self.resets.load(Ordering::SeqCst))
    }

    /// Asks the service a question and keeps what came of it, unless the account may have changed meanwhile:
    /// then the answer is of another account, and is dropped. When the plugin's own count held a request of it back,
    /// nothing is kept and the question stays asked: the seconds until the count has room are returned, and the
    /// question is to be asked again.
    fn work(&self, question: Question, generation: u64) -> Option<u32> {
        if self.generation() != generation {
            return None;
        }
        if let Question::Item(id, _) = &question {
            // Asked for another who waits, and answered while this one waited: not asked twice.
            let now = (self.clock)();
            let mut answers = self.answers();
            let fresh = (answers.items.get(id))
                .is_some_and(|(asked, life, _)| now.saturating_sub(*asked) < *life);
            if fresh && answers.generation == generation {
                answers.asked.remove(&question);
                return None;
            }
        }
        let mut held = None;
        // Where panics unwind, a request that panics is a failed one, which is said to who asked.
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut library = self.library.lock().unwrap_or_else(PoisonError::into_inner);
            library.of(generation);
            library.asking_as(question.urgency());
            let answer = match &question {
                Question::Item(id, _) => library.item(id).map(Answer::Item),
                Question::Children(id, cursor, limit) => library
                    .children(id, cursor.as_deref(), *limit)
                    .map(Answer::Page),
                Question::Search(query, kinds, cursor, limit) => library
                    .search(query, kinds, cursor.as_deref(), *limit, self.audiobooks)
                    .map(Answer::Page),
                Question::Favourite(id, favourite) => {
                    library.set_favourite(id, *favourite).map(|()| Answer::Done)
                }
            };
            held = library.held();
            answer
        }))
        .unwrap_or_else(|_| Err(Error::Other("a request of the service failed".into())));
        if held.is_some() {
            return held;
        }
        let now = (self.clock)();
        let mut answers = self.answers();
        if answers.generation != generation || self.generation() != generation {
            return None;
        }
        answers.asked.remove(&question);
        match answer {
            Ok(answer) => answers.remember(now, question, answer),
            Err(error) => answers.fail(now, question, error),
        }
        None
    }
}

/// The source of one account.
pub struct Spotify {
    shared: Shared,
    asking: Asking,
    /// The questions for the worker, and whether it was started.
    queue: Arc<Queue>,
    worker: bool,
    /// Set when the source is dropped: the worker ends after the request under way, and asks none of the
    /// questions that still wait.
    dropped: Arc<AtomicBool>,
    /// Whether the shelf of audiobooks is among the roots.
    audiobooks: bool,
    /// The name of the worker's thread.
    thread: String,
}

impl core::fmt::Debug for Spotify {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Spotify {{ asking: {:?}, .. }}", self.asking)
    }
}

impl Spotify {
    /// The source of the account `client` is for. The service is asked on a thread of the source's own.
    pub fn new(client: Client) -> Self {
        Self::asking(client, Asking::Background)
    }

    /// As [`new`](Self::new), with the service asked at once, on the caller's thread: for tests.
    pub fn answering_at_once(client: Client) -> Self {
        Self::asking(client, Asking::AtOnce)
    }

    fn asking(client: Client, asking: Asking) -> Self {
        Self {
            shared: Shared {
                clock: client.clock(),
                library: Arc::new(Mutex::new(Library::new(client.clone()))),
                answers: Arc::default(),
                client,
                resets: Arc::default(),
                audiobooks: false,
            },
            asking,
            queue: Arc::default(),
            worker: false,
            dropped: Arc::default(),
            audiobooks: false,
            thread: "jukelet-spotify".into(),
        }
    }

    /// Names the worker's thread with a number, for a source that has a library for each of several accounts: by
    /// its place among them and not by the account's key, which is the household's own word.
    #[must_use]
    pub fn numbered(mut self, number: usize) -> Self {
        self.thread = format!("jukelet-spotify-{number}");
        self
    }

    /// Shows the shelf of audiobooks among the roots. The service has audiobooks in a few markets only and does
    /// not tell an app which market an account is in, so the household says whether its account has them (D177).
    #[must_use]
    pub fn with_audiobooks(mut self, audiobooks: bool) -> Self {
        self.audiobooks = audiobooks;
        self.shared.audiobooks = audiobooks;
        self
    }

    /// Does something with the account's client, as finishing a sign-in or reading how it stands. It waits for
    /// nothing the source asks: the client it is given is a handle of its own.
    pub fn with_client<T>(&mut self, act: impl FnOnce(&mut Client) -> T) -> T {
        act(&mut self.shared.client)
    }

    /// Forgets what the service said, so that everything is asked for again. A sign-in and a sign-out do this by
    /// themselves.
    pub fn forget_answers(&mut self) {
        self.shared.resets.fetch_add(1, Ordering::SeqCst);
    }

    /// How many questions wait for the service's answer or are being asked.
    pub fn questions_open(&self) -> usize {
        self.shared.answers().asked.len()
    }

    fn shelves(&self) -> impl Iterator<Item = Shelf> + '_ {
        (Shelf::ALL.into_iter()).filter(|shelf| self.audiobooks || *shelf != Shelf::Audiobooks)
    }

    fn shelf(&self, id: &str) -> Option<Shelf> {
        Shelf::of(id).filter(|shelf| self.shelves().any(|shown| shown == *shelf))
    }

    /// The answer to a question, if it has come; else the question is asked, once, and the answer is `timeout`
    /// until it comes.
    fn answer(&mut self, question: Question) -> Result<Answer, Error> {
        let generation = self.shared.generation();
        let now = (self.shared.clock)();
        {
            // One look decides whether the question is known, waits already, or is to be asked.
            let mut answers = self.shared.answers();
            answers.of(generation);
            if let Some(answer) = answers.known(now, &question) {
                return answer;
            }
            if answers.asked.contains(&question) {
                // Not come yet: the host asks again in a moment.
                return Err(Error::Timeout);
            }
            let class = question.class();
            let of_class = (answers.asked.iter()).filter(|asked| asked.class() == class);
            if of_class.count() >= QUESTIONS_WAITING {
                // No room to wait: the host asks again in a moment.
                return Err(Error::Timeout);
            }
            answers.number(&question);
            answers.asked.insert(question.clone());
        }
        match self.asking {
            Asking::AtOnce => {
                if self.shared.work(question.clone(), generation).is_some() {
                    // Held back by the plugin's own count: asked again when the host asks again.
                    self.shared.answers().asked.remove(&question);
                    return Err(Error::Timeout);
                }
                let known = self.shared.answers().known(now, &question);
                known.unwrap_or(Err(Error::Timeout))
            }
            Asking::Background => {
                if self.start_worker().is_err() {
                    // No worker: the question is not left waiting, and the next one tries for a worker again.
                    self.shared.answers().asked.remove(&question);
                    return Err(Error::Other("no thread to ask the service".into()));
                }
                self.queue.push(question, generation, false);
                Err(Error::Timeout)
            }
        }
    }

    /// Starts the worker with the first question. It asks the most urgent question that waits; one that the plugin's
    /// own count holds back is put back ahead of its class, and the worker rests until another question comes or a
    /// moment passes, and then takes the most urgent again: a list a press opens is asked while descriptions wait for
    /// room.
    fn start_worker(&mut self) -> Result<(), ()> {
        if self.worker {
            return Ok(());
        }
        let shared = self.shared.clone();
        let dropped = self.dropped.clone();
        let queue = self.queue.clone();
        std::thread::Builder::new()
            .name(self.thread.clone())
            .spawn(move || {
                // Ends when the source, which holds the other end, is dropped.
                while let Some((question, generation)) = queue.next() {
                    if dropped.load(Ordering::SeqCst) {
                        return;
                    }
                    // Where panics unwind, whatever panics around a request costs that question only: it is no
                    // longer taken as asked, so it is asked again, and the worker goes on with the questions that
                    // wait. A build that aborts on a panic ends with it.
                    let worked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        shared.work(question.clone(), generation)
                    }));
                    match worked {
                        Ok(Some(seconds)) => {
                            let class = question.class();
                            queue.push(question, generation, true);
                            let longest = std::time::Duration::from_secs(seconds.into());
                            queue.rest(LOOK_AGAIN.min(longest), class);
                        }
                        Ok(None) => {}
                        Err(_) => {
                            shared.answers().asked.remove(&question);
                        }
                    }
                }
            })
            .map_err(|_| ())?;
        self.worker = true;
        Ok(())
    }

    fn item(&mut self, id: ExternalId, asker: For) -> Result<Item, Error> {
        if let Some(shelf) = Shelf::of(&id) {
            return match self.shelf(&id) {
                Some(_) => Ok(shelf.item()),
                None => Err(Error::NotFound),
            };
        }
        match self.answer(Question::Item(id, asker))? {
            Answer::Item(item) => Ok(item),
            _ => Err(Error::Other("an item was asked for".into())),
        }
    }
}

impl Drop for Spotify {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
        self.queue.drop_all();
    }
}

/// The tree of a source of this crate, which always offers one.
pub fn tree_of(source: &mut Spotify) -> &mut dyn TreeProvider {
    source
}

impl Source for Spotify {
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Item>, Error> {
        Ok(self.shelves().map(Shelf::item).collect())
    }

    fn get(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Item, Error> {
        self.item(id, For::Description)
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        if Shelf::of(&id).is_some() && self.shelf(&id).is_none() {
            return Err(Error::NotFound);
        }
        // What is played holds nothing; it is asked for itself, so that one the service does not have is said so,
        // and one that is remembered asks nothing.
        if library::holds_nothing(&id) {
            return self.item(id, For::Press).map(|_| ItemPage {
                items: Vec::new(),
                next: None,
            });
        }
        match self.answer(Question::Children(id, page.cursor, page.limit))? {
            Answer::Page(page) => Ok(page),
            _ => Err(Error::Other("a page was asked for".into())),
        }
    }

    /// A track, an episode and a chapter are played by the service's URI for them, which is the identifier.
    fn forms(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        let item = self.item(id, For::Playing)?;
        Ok(match item.playable {
            true => vec![PlayableForm::ServiceUri(ServiceUri {
                service: library::SERVICE.into(),
                uri: item.external,
            })],
            false => Vec::new(),
        })
    }

    /// Every picture is at an address of the service, which the host fetches; the source hands none over.
    fn artwork(
        &mut self,
        _id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Picture, Error> {
        Err(Error::NotFound)
    }

    /// What the service's catalogue has for the query, ten results a request at most ([`library`] says how).
    fn search(
        &mut self,
        query: String,
        mut kinds: Vec<ItemKind>,
        page: Page,
        _account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        if query.trim().is_empty() {
            return Ok(ItemPage {
                items: Vec::new(),
                next: None,
            });
        }
        // The same search is one question whatever the order its kinds are named in.
        kinds.sort_by_key(|kind| *kind as u8);
        kinds.dedup();
        let question = Question::Search(query.trim().to_owned(), kinds, page.cursor, page.limit);
        match self.answer(question)? {
            Answer::Page(page) => Ok(page),
            _ => Err(Error::Other("a page was asked for".into())),
        }
    }

    /// Marks the item at the account: `PUT` or `DELETE /me/library`.
    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        _account: Option<AccountId>,
    ) -> Result<(), Error> {
        if Shelf::of(&id).is_some() {
            return match self.shelf(&id) {
                Some(_) => Err(Error::NotSupported),
                None => Err(Error::NotFound),
            };
        }
        match self.answer(Question::Favourite(id, favourite))? {
            Answer::Done => Ok(()),
            _ => Err(Error::Other("a mark was asked for".into())),
        }
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}

impl TreeProvider for Spotify {
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Node>, Error> {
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

    fn child_nodes(
        &mut self,
        key: String,
        _page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<NodePage, Error> {
        self.shelf(&key).ok_or(Error::NotFound)?;
        Ok(NodePage {
            nodes: Vec::new(),
            next: None,
        })
    }

    fn entries(
        &mut self,
        key: String,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.shelf(&key).ok_or(Error::NotFound)?;
        Source::children(self, key, page, None)
    }

    /// The source does not search its shelves: the core filters the entries it has listed.
    fn entries_by_prefix(
        &mut self,
        key: String,
        _prefix: String,
        _page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.shelf(&key).ok_or(Error::NotFound)?;
        Err(Error::NotSupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mark asked, answered and said leaves no number behind, and nor does one taken back before its answer came.
    #[test]
    fn the_numbers_of_a_mark_go_once_it_is_said() {
        let mut answers = Answers::default();
        let mark = Question::Favourite("spotify:track:madeUpTrack1".into(), true);
        let unmark = Question::Favourite("spotify:track:madeUpTrack1".into(), false);
        answers.number(&mark);
        answers.asked.insert(mark.clone());
        // Taken back before the service answered the mark.
        answers.number(&unmark);
        answers.asked.insert(unmark.clone());
        answers.asked.remove(&mark);
        answers.remember(1, mark.clone(), Answer::Done);
        assert!(
            answers.known(1, &mark).is_none(),
            "an answer to a mark taken back"
        );
        answers.asked.remove(&unmark);
        answers.remember(2, unmark.clone(), Answer::Done);
        assert!(matches!(answers.known(2, &unmark), Some(Ok(Answer::Done))));
        assert!(answers.latest.is_empty() && answers.numbers.is_empty());
        assert!(
            answers.done.is_empty(),
            "what came of the mark taken back is not kept either"
        );
    }
}
