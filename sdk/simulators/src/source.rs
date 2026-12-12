use jukelet_plugin_api::source::{AccountState, AuthBegun, AuthError, BringBack, SignedIn, Source};
use jukelet_plugin_api::tree_provider::{Node as TreeNode, NodeKind, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    AccountId, Artwork, ContentPolicy, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture,
    PlayableForm,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// When an account's sign-in runs out, why it is not kept, and why the source cannot say when it runs out.
type Said = (Option<u64>, Option<String>, Option<String>);

/// Where the simulated service sends a browser back to after a sign-in.
const BACK: &str = "https://sign-in.example/back";

/// Whether two states are the same, compared in a time that depends on their lengths only, as the contract asks.
fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && (left.iter().zip(right)).fold(0, |differ, (left, right)| differ | (left ^ right)) == 0
}

/// The accounts of a simulated source and whether each is signed in (F-SRC-9, F-SRC-10). A copy is a hand on the
/// same accounts: a test keeps one, and lets a sign-in run out or signs in again while the source is in use.
#[derive(Debug, Clone, Default)]
pub struct Accounts {
    states: Rc<RefCell<BTreeMap<String, bool>>>,
    /// Whether the source cannot say its accounts now.
    unsaid: Rc<Cell<bool>>,
    /// What the source says of an account beside whether it is signed in: when its sign-in runs out, and why it
    /// is not kept.
    said: Rc<RefCell<BTreeMap<String, Said>>>,
    /// The accounts a sign-in was begun for and not finished, each with the state the host gave it.
    begun: Rc<RefCell<BTreeMap<String, String>>>,
    /// The accounts that the sign-in begun last for them signed in.
    done: Rc<RefCell<std::collections::BTreeSet<String>>>,
    /// How many times the source answers `timeout` to what is brought back before it answers, as a source that
    /// asks its service does.
    slow: Rc<Cell<u32>>,
    /// What is being brought back, for which account, and how many more times it is answered `timeout`.
    asking: Rc<RefCell<Option<(String, String, u32)>>>,
}

impl Accounts {
    /// These accounts, all signed in.
    pub fn signed_in(accounts: &[&str]) -> Self {
        let accounts = accounts.iter().map(|account| ((*account).to_owned(), true));
        Self {
            states: Rc::new(RefCell::new(accounts.collect())),
            ..Self::default()
        }
    }

    /// The sign-in of `account` runs out: the source says so from now on. An account the source did not have is one
    /// it has now, not signed in.
    pub fn run_out(&self, account: &str) {
        self.states.borrow_mut().insert(account.to_owned(), false);
    }

    /// `account` is signed in, again or for the first time.
    pub fn sign_in(&self, account: &str) {
        self.states.borrow_mut().insert(account.to_owned(), true);
    }

    /// The source says from now on that the sign-in of `account` runs out at this time, in seconds since 1970, or
    /// that it does not know when.
    pub fn runs_out_at(&self, account: &str, at: Option<u64>) {
        self.said
            .borrow_mut()
            .entry(account.to_owned())
            .or_default()
            .0 = at;
    }

    /// The source says from now on that it cannot say when the sign-in of `account` runs out, for this reason, in
    /// place of a time; or, with none, that it has nothing to say of that.
    pub fn runs_out_unknown(&self, account: &str, reason: Option<&str>) {
        let mut said = self.said.borrow_mut();
        let said = said.entry(account.to_owned()).or_default();
        said.2 = reason.map(str::to_owned);
        if reason.is_some() {
            said.0 = None;
        }
    }

    /// The source says from now on that it could not keep the sign-in of `account`, for this reason, or that it
    /// keeps it.
    pub fn not_kept(&self, account: &str, reason: Option<&str>) {
        self.said
            .borrow_mut()
            .entry(account.to_owned())
            .or_default()
            .1 = reason.map(str::to_owned);
    }

    /// What a person brings back from the simulated service's page to finish the sign-in begun at `open`, the
    /// address [`Source::begin_auth`] gave: the address its browser ends at, with the code that signs the account in
    /// and the sign-in's state. Anything else is not the answer, but for [`Accounts::refusal`].
    pub fn answer(open: &str) -> String {
        let (account, state) = Self::begun_at(open);
        format!("{BACK}?code={}&state={state}", Self::code(&account))
    }

    /// What a person brings back when the simulated service refuses the sign-in begun at `open`.
    pub fn refusal(open: &str) -> String {
        let (_, state) = Self::begun_at(open);
        format!("{BACK}?error=access_denied&state={state}")
    }

    /// The code the simulated service answers with for `account`, which a page that the answer was handed on to
    /// gives with the state alone: `?code=<code>&state=<state>`.
    pub fn code(account: &str) -> String {
        format!("signed-in-{account}")
    }

    /// The account and the state of the address a sign-in was begun at.
    fn begun_at(open: &str) -> (String, String) {
        let field = |name: &str| {
            (open
                .split_once('?')
                .map_or("", |(_, query)| query)
                .split('&'))
            .filter_map(|pair| pair.split_once('='))
            .find_map(|(field, value)| (field == name).then(|| value.to_owned()))
            .unwrap_or_default()
        };
        (field("account"), field("state"))
    }

    /// The source answers `timeout` this many times to what is brought back for a sign-in before it answers, from
    /// now on: the host brings the same again meanwhile.
    pub fn answer_after(&self, timeouts: u32) {
        self.slow.set(timeouts);
    }

    fn begin(&self, account: &str, state: &str) -> Result<AuthBegun, Error> {
        if self.states.borrow().is_empty() {
            return Err(Error::NotSupported);
        }
        if !self.states.borrow().contains_key(account) {
            return Err(Error::NotFound);
        }
        if !jukelet_plugin_api::sign_in::valid_state(state) {
            return Err(Error::Other("not a state the host gives".into()));
        }
        (self.begun.borrow_mut()).insert(account.to_owned(), state.to_owned());
        self.done.borrow_mut().remove(account);
        Ok(AuthBegun {
            open: format!("https://sign-in.example/authorize?account={account}&state={state}"),
            bring_back: BringBack::RedirectedAddress,
        })
    }

    fn finish(&self, account: &str, input: &str) -> Result<SignedIn, AuthError> {
        if self.states.borrow().is_empty() {
            return Err(AuthError::Failed(Error::NotSupported));
        }
        if !self.states.borrow().contains_key(account) {
            return Err(AuthError::Failed(Error::NotFound));
        }
        // Once the sign-in begun last signed the account in, that is the answer to whatever is brought, while the
        // account is signed in: not after its sign-in ran out.
        if self.states.borrow().get(account) != Some(&true) {
            self.done.borrow_mut().remove(account);
        }
        if self.done.borrow().contains(account) {
            return Ok(SignedIn {
                who: Some(format!("simulated {account}")),
            });
        }
        let Some(state) = self.begun.borrow().get(account).cloned() else {
            return Err(AuthError::NotBegun);
        };
        if self.slow.get() > 0 {
            let mut asking = self.asking.borrow_mut();
            match asking.as_mut() {
                Some((of, brought, left)) if of == account && brought == input => {
                    if *left > 0 {
                        *left -= 1;
                        return Err(AuthError::Failed(Error::Timeout));
                    }
                    *asking = None;
                }
                _ => {
                    *asking = Some((account.to_owned(), input.to_owned(), self.slow.get() - 1));
                    return Err(AuthError::Failed(Error::Timeout));
                }
            }
        }
        // The address the simulated service sends a browser to, or its fields alone, as a page handed them on.
        let not_the_answer = |why: &str| Err(AuthError::NotTheAnswer(why.into()));
        let Some(query) = (input.strip_prefix(BACK).unwrap_or(input)).strip_prefix('?') else {
            return not_the_answer(
                "it is not the address the simulated service sends a browser to",
            );
        };
        let fields: BTreeMap<&str, &str> = (query.split('&'))
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let given = fields.get("state").copied().unwrap_or_default();
        if !same(given.as_bytes(), state.as_bytes()) {
            return not_the_answer("it is not the answer to the sign-in begun last");
        }
        if fields.contains_key("error") {
            self.begun.borrow_mut().remove(account);
            return Err(AuthError::Refused("the sign-in was not agreed to".into()));
        }
        if fields.get("code").copied() != Some(Self::code(account).as_str()) {
            return not_the_answer("the simulated service signed in no such account");
        }
        self.begun.borrow_mut().remove(account);
        self.done.borrow_mut().insert(account.to_owned());
        self.sign_in(account);
        Ok(SignedIn {
            who: Some(format!("simulated {account}")),
        })
    }

    fn end(&self, account: &str) -> Result<(), Error> {
        if self.states.borrow().is_empty() {
            return Err(Error::NotSupported);
        }
        if !self.states.borrow().contains_key(account) {
            return Err(Error::NotFound);
        }
        self.begun.borrow_mut().remove(account);
        self.done.borrow_mut().remove(account);
        self.run_out(account);
        Ok(())
    }

    /// Whether the source fails to say its accounts from now on, as a plugin whose own store cannot be read: it
    /// answers [`Error::Other`] to the question while `unsaid`, and everything else as before.
    pub fn fail_to_say(&self, unsaid: bool) {
        self.unsaid.set(unsaid);
    }

    fn states(&self) -> Result<Vec<AccountState>, Error> {
        if self.unsaid.get() {
            return Err(Error::Other("the accounts cannot be read".into()));
        }
        Ok((self.states.borrow().iter())
            .map(|(account, authorised)| {
                let (expires_at, not_kept, expires_unknown) =
                    (self.said.borrow().get(account).cloned()).unwrap_or_default();
                AccountState {
                    account: account.clone(),
                    authorised: *authorised,
                    expires_at,
                    not_kept,
                    expires_unknown,
                }
            })
            .collect())
    }

    fn is_signed_in(&self, account: &str) -> bool {
        self.states.borrow().get(account) == Some(&true)
    }

    fn has_some(&self) -> bool {
        !self.states.borrow().is_empty()
    }

    /// Whether the source can ask its service: it has no accounts, or one of them is signed in.
    fn any_signed_in(&self) -> bool {
        let accounts = self.states.borrow();
        accounts.is_empty() || accounts.values().any(|authorised| *authorised)
    }
}

/// How a simulated source's service limits it, for a test to set while the source is in use: a copy is a hand on the
/// same limit. While a wait is set, the source answers every call that would ask its service `rate-limited` with
/// that many seconds, as a service that answers "too many requests" does; what it says of its accounts and its
/// sign-ins it knows without the service, and answers.
#[derive(Debug, Clone, Default)]
pub struct Throttle {
    wait: Rc<Cell<u32>>,
    /// The wait that the calls of the source's tree alone are answered with.
    exploring: Rc<Cell<u32>>,
    /// How many more calls are answered before `then` becomes the wait, if a wait is to begin later.
    after: Rc<Cell<Option<(u64, u32)>>>,
    asked: Rc<Cell<u64>>,
}

impl Throttle {
    /// The service asks to wait `seconds` from now on, at every call; 0 lifts the limit.
    pub fn wait(&self, seconds: u32) {
        self.wait.set(seconds);
    }

    /// The source holds its exploration back for `seconds` from now on, to keep room for what plays, as a plugin
    /// with a ceiling of its own does: the calls of its tree are answered `rate-limited`, and the others are
    /// answered. 0 lifts it.
    pub fn wait_to_explore(&self, seconds: u32) {
        self.exploring.set(seconds);
    }

    /// The service answers `calls` more calls and asks to wait `seconds` from then on, as a limit that is met in
    /// the middle of a listing.
    pub fn wait_after(&self, calls: u64, seconds: u32) {
        self.after.set(Some((calls, seconds)));
    }

    /// How many calls reached the source that would ask its service, limited or not.
    pub fn asked(&self) -> u64 {
        self.asked.get()
    }

    /// One call that would ask the service: of the source's tree if `exploring`.
    fn pass(&self, exploring: bool) -> Result<(), Error> {
        self.asked.set(self.asked.get() + 1);
        match self.after.get() {
            Some((0, seconds)) => {
                self.after.set(None);
                self.wait.set(seconds);
            }
            Some((calls, seconds)) => self.after.set(Some((calls - 1, seconds))),
            None => {}
        }
        match (self.wait.get(), self.exploring.get()) {
            (0, 0) => Ok(()),
            (0, seconds) if exploring => Err(Error::RateLimited(seconds)),
            (0, _) => Ok(()),
            (seconds, _) => Err(Error::RateLimited(seconds)),
        }
    }
}

/// The favourites that a simulated source's service keeps for each account (contract 0.13), for a test to read while the
/// source is in use: a copy is a hand on the same marks. The marks of nobody in particular, for a source without
/// accounts, are under none.
#[derive(Debug, Clone, Default)]
pub struct Favourites {
    marked: Rc<RefCell<BTreeMap<Option<String>, BTreeSet<String>>>>,
    /// How many times the source answers `timeout` to a mark before it answers, as a source that asks its service
    /// does.
    slow: Rc<Cell<u32>>,
    /// The mark being asked for and how many more times it is answered `timeout`.
    asking: Rc<RefCell<Option<(Mark, u32)>>>,
    /// How many marks reached the source, answered or not.
    asked: Rc<Cell<u64>>,
}

/// A mark as a source is asked for it: the account, the identifier, and whether it is marked or taken away.
type Mark = (Option<String>, String, bool);

impl Favourites {
    /// The identifiers of what `account` has marked, in the order of the identifiers.
    pub fn of(&self, account: Option<&str>) -> Vec<String> {
        (self.marked.borrow().get(&account.map(str::to_owned)))
            .map(|marked| marked.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// The source answers `timeout` this many times to a mark before it marks, from now on: the host asks the same
    /// again meanwhile.
    pub fn answer_after(&self, timeouts: u32) {
        self.slow.set(timeouts);
    }

    /// How many times the source was asked to mark or unmark something.
    pub fn asked(&self) -> u64 {
        self.asked.get()
    }

    fn set(&self, account: Option<&str>, id: &str, favourite: bool) -> Result<(), Error> {
        self.asked.set(self.asked.get() + 1);
        let account = account.map(str::to_owned);
        if self.slow.get() > 0 {
            let mut asking = self.asking.borrow_mut();
            let mark = (account.clone(), id.to_owned(), favourite);
            match asking.as_mut() {
                Some((asked, left)) if *asked == mark => {
                    if *left > 0 {
                        *left -= 1;
                        return Err(Error::Timeout);
                    }
                    *asking = None;
                }
                _ => {
                    *asking = Some((mark, self.slow.get() - 1));
                    return Err(Error::Timeout);
                }
            }
        }
        let mut marked = self.marked.borrow_mut();
        let marked = marked.entry(account).or_default();
        match favourite {
            true => marked.insert(id.to_owned()),
            false => marked.remove(id),
        };
        Ok(())
    }
}

/// One entry of a simulated catalogue: an item with the forms it can be played in and what is inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: ExternalId,
    pub title: String,
    /// The playable forms, in order of preference; empty for something that can only be opened.
    pub forms: Vec<PlayableForm>,
    pub children: Vec<Node>,
    /// The picture the source hands over as the item's artwork, if it has one.
    pub picture: Option<Picture>,
    /// The address of the item's artwork, which a host fetches itself, in place of a picture handed over
    /// ([`Node::with_picture_at`]).
    pub picture_at: Option<String>,
    /// What kind of item it is: a folder for [`Node::folder`] and a track for [`Node::track`] unless changed.
    pub kind: Option<ItemKind>,
    /// What the source asks of how it is played: nothing unless changed.
    pub policy: ContentPolicy,
    /// For how many seconds the source lets a host keep the entry: as long as the host keeps anything unless changed.
    pub cache_for: Option<u32>,
    /// The account that alone can read the entry, if only one can ([`Node::only_for`]).
    pub only: Option<String>,
    /// Whether the source's tree lists the entry as an entry of the node it is in, though it can only be opened
    /// ([`Node::listed`]).
    pub listed: bool,
    /// The containers the source says it keeps the entry in, the nearest first, in place of the entries it is inside
    /// in the catalogue ([`Node::kept_in`]).
    pub kept_in: Option<Vec<ExternalId>>,
}

impl Node {
    /// Something to open: an album, a folder, a category.
    pub fn folder(id: &str, title: &str, children: Vec<Node>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            forms: Vec::new(),
            children,
            picture: None,
            picture_at: None,
            kind: Some(ItemKind::Folder),
            policy: ContentPolicy::default(),
            cache_for: None,
            only: None,
            listed: false,
            kept_in: None,
        }
    }

    /// Something to play in one form.
    pub fn track(id: &str, title: &str, form: PlayableForm) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            forms: vec![form],
            children: Vec::new(),
            picture: None,
            picture_at: None,
            kind: Some(ItemKind::Track),
            policy: ContentPolicy::default(),
            cache_for: None,
            only: None,
            listed: false,
            kept_in: None,
        }
    }

    /// The same entry, with what is inside it, as one that only `account` has, as a playlist that is private to one
    /// account of a service: the library of an account is every entry that is not another's. Asked for another
    /// account, the source does not have the entry and lists nothing of it. Asked for nobody in particular, it
    /// answers [`Error::AuthorisationNeeded`] for the entry while that account is not signed in, whatever it answers
    /// for its other entries, and a list that the entry is in names it all the same.
    pub fn only_for(self, account: &str) -> Self {
        Self {
            only: Some(account.to_owned()),
            ..self
        }
    }

    /// The same entry as one that the source's tree lists among the entries of the node it is in, and not as a node of
    /// its own, though it can only be opened: an artist or an album of a service's library, which the library lists
    /// as items to enter. What it holds is what [`Source::children`] gives, as for any item.
    pub fn listed(self) -> Self {
        Self {
            listed: true,
            ..self
        }
    }

    /// The same entry as one its source also offers in `form`: for a folder, a container that can be played whole
    /// where the output takes that form, as an album of a service is by the service's own client, and through its
    /// entries elsewhere.
    pub fn offered_as(mut self, form: PlayableForm) -> Self {
        self.forms.push(form);
        self
    }

    /// The same entry as another kind of item, or as one whose kind the source does not know.
    pub fn with_kind(self, kind: Option<ItemKind>) -> Self {
        Self { kind, ..self }
    }

    /// The same entry, with a service's terms that no other sound is heard over it (`no-overlap`), as a Spotify
    /// track's are.
    pub fn without_overlap(self) -> Self {
        Self {
            policy: ContentPolicy {
                no_overlap: true,
                ..self.policy
            },
            ..self
        }
    }

    /// The same entry, with all that a service's terms ask of how it is played and shown.
    pub fn with_policy(self, policy: ContentPolicy) -> Self {
        Self { policy, ..self }
    }

    /// The same entry, as one a host may keep for `seconds` only where it outlives the program (`cache-for`), as a
    /// service's terms that allow temporary caching ask; for no time, not at all.
    pub fn kept_for(self, seconds: u32) -> Self {
        Self {
            cache_for: Some(seconds),
            ..self
        }
    }

    /// The same entry, as one its source keeps inside `ancestors`, the nearest first, wherever the catalogue has it: a
    /// service's track of a recital is inside its album and its own artists, not the artist the album is listed under.
    pub fn kept_in(self, ancestors: &[&str]) -> Self {
        Self {
            kept_in: Some(ancestors.iter().map(|&ancestor| ancestor.into()).collect()),
            ..self
        }
    }

    /// The same entry, with this picture as its artwork.
    pub fn with_picture(self, picture: Picture) -> Self {
        Self {
            picture: Some(picture),
            ..self
        }
    }

    /// The same entry, with its artwork at `address`, which a host fetches itself, as a service's cover is.
    pub fn with_picture_at(self, address: &str) -> Self {
        Self {
            picture_at: Some(address.into()),
            ..self
        }
    }

    /// The entry as an item, inside the entries `ancestors` names, the nearest first.
    fn item(&self, ancestors: Vec<ExternalId>) -> Item {
        Item {
            external: self.id.clone(),
            title: self.title.clone(),
            subtitle: None,
            duration_ms: None,
            artwork: (self.picture_at.clone().map(Artwork::Url))
                .or_else(|| self.picture.as_ref().map(|_| Artwork::FromSource)),
            playable: !self.forms.is_empty(),
            has_children: !self.children.is_empty(),
            kind: self.kind,
            number: None,
            released: None,
            policy: self.policy,
            cache_for: self.cache_for,
            ancestors: self.kept_in.clone().unwrap_or(ancestors),
        }
    }

    /// The entries inside this one, which is inside `ancestors`, that `account` has, as items.
    fn child_items<'a>(
        &'a self,
        ancestors: &[ExternalId],
        account: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a Node, Item)> + 'a {
        let within: Vec<ExternalId> = core::iter::once(self.id.clone())
            .chain(ancestors.iter().cloned())
            .collect();
        (self.children.iter())
            .filter(move |child| child.is_of(account))
            .map(move |child| (child, child.item(within.clone())))
    }

    /// Whether the entry is in the library of `account`: it is not another's. Everything is, for nobody in particular.
    fn is_of(&self, account: Option<&str>) -> bool {
        match (&self.only, account) {
            (Some(only), Some(account)) => only == account,
            _ => true,
        }
    }

    /// This entry and every entry inside it that `account` has, as items, in the order of the catalogue, this one
    /// first: this one inside `ancestors`.
    fn all_of<'a>(
        &'a self,
        ancestors: Vec<ExternalId>,
        account: Option<&str>,
        all: &mut Vec<(&'a Node, Item)>,
    ) {
        if !self.is_of(account) {
            return;
        }
        let within: Vec<ExternalId> = core::iter::once(self.id.clone())
            .chain(ancestors.iter().cloned())
            .collect();
        all.push((self, self.item(ancestors)));
        for child in &self.children {
            child.all_of(within.clone(), account, all);
        }
    }

    /// The entry `id` inside this one in the library of `account`, with the entries it is inside of, the nearest
    /// first, up to this one.
    fn find_of(&self, id: &str, account: Option<&str>) -> Option<(&Node, Vec<ExternalId>)> {
        if !self.is_of(account) {
            return None;
        }
        if self.id == id {
            return Some((self, Vec::new()));
        }
        let (found, mut ancestors) =
            (self.children.iter()).find_map(|child| child.find_of(id, account))?;
        ancestors.push(self.id.clone());
        Some((found, ancestors))
    }
}

/// A source with a fixed catalogue, and a tree of it (ADR 0032): every entry that can only be opened is a node,
/// keyed by its identifier, with such entries inside it as its child nodes and the others as its entries, but for
/// one that is [`listed`](Node::listed) as an entry.
///
/// It has no accounts unless it is given some ([`with_accounts`](Self::with_accounts)). With accounts, it is a
/// service that asks for a sign-in, and each account has a library: the catalogue without what is another account's
/// ([`Node::only_for`]). A call for an account is answered from its library while it is signed in, and with
/// [`Error::AuthorisationNeeded`] while it is not, or when the source has no such account. A call for nobody in
/// particular is answered from the whole catalogue while any account is signed in, but for an entry whose one account
/// is not, and with [`Error::AuthorisationNeeded`] while none is.
#[derive(Debug, Clone)]
pub struct SimulatedSource {
    roots: Vec<Node>,
    accounts: Accounts,
    throttle: Throttle,
    favourites: Favourites,
}

impl SimulatedSource {
    /// A source that offers `roots` and everything inside them. Identifiers must be distinct in the whole
    /// catalogue.
    pub fn new(roots: Vec<Node>) -> Self {
        Self {
            roots,
            accounts: Accounts::default(),
            throttle: Throttle::default(),
            favourites: Favourites::default(),
        }
    }

    /// The same source, keeping the favourites its service is asked to mark in these, which the caller keeps a hand
    /// on.
    pub fn with_favourites(self, favourites: Favourites) -> Self {
        Self { favourites, ..self }
    }

    /// The same source as a service with these accounts, which the caller keeps a hand on.
    pub fn with_accounts(self, accounts: Accounts) -> Self {
        Self { accounts, ..self }
    }

    /// The same source behind a service that may limit it, which the caller keeps a hand on.
    pub fn with_throttle(self, throttle: Throttle) -> Self {
        Self { throttle, ..self }
    }

    fn find(&self, id: &str, account: Option<&str>) -> Result<&Node, Error> {
        self.locate(id, account).map(|(node, _)| node)
    }

    /// The entry `id` in the library of `account`, with the entries it is inside of, the nearest first.
    fn locate(&self, id: &str, account: Option<&str>) -> Result<(&Node, Vec<ExternalId>), Error> {
        self.signed_in(account)?;
        self.placed(id, account)
    }

    /// As [`Self::locate`], for a call that has passed the service's limit and its sign-in.
    fn placed(&self, id: &str, account: Option<&str>) -> Result<(&Node, Vec<ExternalId>), Error> {
        let found = (self.roots.iter())
            .find_map(|root| root.find_of(id, account))
            .ok_or(Error::NotFound)?;
        match &found.0.only {
            Some(only) if !self.accounts.is_signed_in(only) => Err(Error::AuthorisationNeeded),
            _ => Ok(found),
        }
    }

    /// Nothing, or that the service asks to wait, or needs a sign-in to answer for `account`. Every call that would
    /// ask the service passes here once.
    fn signed_in(&self, account: Option<&str>) -> Result<(), Error> {
        self.asked(account, false)
    }

    /// The same for a call of the source's tree, which is exploration.
    fn exploring(&self, account: Option<&str>) -> Result<(), Error> {
        self.asked(account, true)
    }

    fn asked(&self, account: Option<&str>, exploring: bool) -> Result<(), Error> {
        self.throttle.pass(exploring)?;
        let signed_in = match account {
            // A source without accounts ignores whom it is asked for.
            Some(account) if self.accounts.has_some() => self.accounts.is_signed_in(account),
            _ => self.accounts.any_signed_in(),
        };
        match signed_in {
            true => Ok(()),
            false => Err(Error::AuthorisationNeeded),
        }
    }

    /// The entry a node of the tree stands for in the library of `account`, with the entries it is inside of.
    fn branch(&self, key: &str, account: Option<&str>) -> Result<(&Node, Vec<ExternalId>), Error> {
        self.exploring(account)?;
        self.placed(key, account)
            .ok()
            .filter(|(node, _)| node.is_branch())
            .ok_or(Error::NotFound)
    }
}

impl Node {
    /// Whether the entry is a node of the tree: it can only be opened, and is not listed as an entry
    /// ([`Node::listed`]).
    fn is_branch(&self) -> bool {
        !self.listed && self.forms.is_empty() && !self.children.is_empty()
    }

    fn tree_node(&self) -> TreeNode {
        TreeNode {
            key: self.id.clone(),
            name: self.title.clone(),
            icon: None,
            kind: if self.children.iter().any(Node::is_branch) {
                NodeKind::Category
            } else {
                NodeKind::Listing
            },
            explicit: None,
        }
    }
}

/// The part of `all` that a page asks for: the cursor is the index of its first.
fn paged<T: Clone>(all: &[T], page: &Page) -> Result<(Vec<T>, Option<String>), Error> {
    let start = match &page.cursor {
        None => 0,
        Some(cursor) => cursor
            .parse::<usize>()
            .ok()
            .filter(|start| *start <= all.len())
            .ok_or_else(|| Error::Other(format!("'{cursor}' is not a cursor of this source")))?,
    };
    let end = all.len().min(start.saturating_add(page.limit as usize));
    Ok((
        all[start..end].to_vec(),
        (end < all.len()).then(|| end.to_string()),
    ))
}

impl TreeProvider for SimulatedSource {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<TreeNode>, Error> {
        self.exploring(account.as_deref())?;
        Ok((self.roots.iter())
            .filter(|root| root.is_branch() && root.is_of(account.as_deref()))
            .map(Node::tree_node)
            .collect())
    }

    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<NodePage, Error> {
        let account = account.as_deref();
        let nodes: Vec<TreeNode> = (self.branch(&key, account)?.0.children.iter())
            .filter(|child| child.is_branch() && child.is_of(account))
            .map(Node::tree_node)
            .collect();
        let (nodes, next) = paged(&nodes, &page)?;
        Ok(NodePage { nodes, next })
    }

    fn entries(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        let account = account.as_deref();
        let (branch, ancestors) = self.branch(&key, account)?;
        let entries: Vec<Item> = (branch.child_items(&ancestors, account))
            .filter(|(child, _)| !child.is_branch())
            .map(|(_, item)| item)
            .collect();
        let (items, next) = paged(&entries, &page)?;
        Ok(ItemPage { items, next })
    }

    /// Entries with a word of their title starting with `prefix`, ignoring case.
    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        let account = account.as_deref();
        let prefix = prefix.to_lowercase();
        let (branch, ancestors) = self.branch(&key, account)?;
        let entries: Vec<Item> = (branch.child_items(&ancestors, account))
            .filter(|(child, _)| !child.is_branch())
            .filter(|(child, _)| {
                (child
                    .title
                    .split(|character: char| !character.is_alphanumeric()))
                .any(|word| word.to_lowercase().starts_with(&prefix))
            })
            .map(|(_, item)| item)
            .collect();
        let (items, next) = paged(&entries, &page)?;
        Ok(ItemPage { items, next })
    }
}

impl Source for SimulatedSource {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Item>, Error> {
        self.signed_in(account.as_deref())?;
        Ok((self.roots.iter())
            .filter(|root| root.is_of(account.as_deref()))
            .map(|root| root.item(Vec::new()))
            .collect())
    }

    fn get(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Item, Error> {
        self.locate(&id, account.as_deref())
            .map(|(node, ancestors)| node.item(ancestors))
    }

    /// The cursor is the index of the first child of the page.
    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        let account = account.as_deref();
        let (parent, ancestors) = self.locate(&id, account)?;
        let children: Vec<Item> = parent
            .child_items(&ancestors, account)
            .map(|(_, item)| item)
            .collect();
        let start = match page.cursor {
            None => 0,
            Some(cursor) => cursor
                .parse::<usize>()
                .ok()
                .filter(|start| *start <= children.len())
                .ok_or_else(|| {
                    Error::Other(format!("'{cursor}' is not a cursor of this source"))
                })?,
        };
        let end = children
            .len()
            .min(start.saturating_add(page.limit as usize));
        Ok(ItemPage {
            items: children[start..end].to_vec(),
            next: (end < children.len()).then(|| end.to_string()),
        })
    }

    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.find(&id, account.as_deref())
            .map(|node| node.forms.clone())
    }

    fn artwork(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Picture, Error> {
        (self.find(&id, account.as_deref())?.picture.clone()).ok_or(Error::NotFound)
    }

    /// The entries of the library of `account`, at any depth, in the order of the catalogue, of which each word of
    /// the query starts a word of the title, ignoring case. The cursor is the index of the first found of the page.
    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        let account = account.as_deref();
        self.exploring(account)?;
        let words = |text: &str| -> Vec<String> {
            (text.split(|character: char| !character.is_alphanumeric()))
                .filter(|word| !word.is_empty())
                .map(str::to_lowercase)
                .collect()
        };
        let asked = words(&query);
        if asked.is_empty() {
            return Ok(ItemPage {
                items: Vec::new(),
                next: None,
            });
        }
        let mut all = Vec::new();
        for root in &self.roots {
            root.all_of(Vec::new(), account, &mut all);
        }
        let found: Vec<Item> = (all.into_iter())
            .filter(|(node, _)| match &node.only {
                Some(only) => self.accounts.is_signed_in(only),
                None => true,
            })
            .filter(|(node, _)| {
                kinds.is_empty() || node.kind.is_some_and(|kind| kinds.contains(&kind))
            })
            .filter(|(node, _)| {
                let title = words(&node.title);
                (asked.iter()).all(|word| title.iter().any(|own| own.starts_with(word)))
            })
            .map(|(_, item)| item)
            .collect();
        let (items, next) = paged(&found, &page)?;
        Ok(ItemPage { items, next })
    }

    /// Marks an entry of the library of `account` at the simulated service, which a test reads with
    /// [`Favourites::of`]. Every entry can be marked.
    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<AccountId>,
    ) -> Result<(), Error> {
        let account = account.as_deref();
        self.locate(&id, account)?;
        let whose = account.filter(|_| self.accounts.has_some());
        self.favourites.set(whose, &id, favourite)
    }

    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        self.accounts.states()
    }

    /// The simulated service sends a browser back to [`BACK`], for a source with accounts.
    fn redirect_address(&mut self) -> Result<Option<String>, Error> {
        Ok((!self.accounts.states.borrow().is_empty()).then(|| BACK.to_owned()))
    }

    fn begin_auth(&mut self, account: String, state: String) -> Result<AuthBegun, Error> {
        self.accounts.begin(&account, &state)
    }

    fn continue_auth(&mut self, account: String, input: String) -> Result<SignedIn, AuthError> {
        self.accounts.finish(&account, &input)
    }

    fn end_auth(&mut self, account: String) -> Result<(), Error> {
        self.accounts.end(&account)
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}
