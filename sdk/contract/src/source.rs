//! The contract suite for sources.

use jukelet_plugin_api::source::{AccountState, AuthError, SignedIn, Source};
use jukelet_plugin_api::types::{Artwork, Error, Item, ItemPage, Page, PlayableForm};
use std::collections::BTreeSet;

/// How many items the suite visits at most, so that it ends on a source with a large or endless catalogue.
const VISIT_LIMIT: usize = 200;

/// Takes a source through its contract. `unknown` is an identifier the source does not have.
///
/// What a source must do:
///
/// - Answer the same question the same way twice: `roots`, `get`, `children` and `forms` are stable.
/// - Describe an item the same way wherever it appears: `get` returns what the listing showed.
/// - Page without gaps or repeats, with no more items on a page than asked for, and reach the same items
///   whatever the page size.
/// - Offer at least one form for an item it calls playable, and none for one it does not, and name the encoding
///   of a stream or a file in words (`crate::is_word`).
/// - Return no children for an item it says has none.
/// - Hand over a PNG or JPEG picture for an item whose artwork is `from-source`, the same twice, and answer
///   `not-found` for any other item; name artwork at a URL by an absolute `http` or `https` address.
/// - Answer `not-found` for an identifier it does not have.
/// - Name as an item's ancestors items it has that can be opened, each once, never the item itself (contract 0.8).
/// - Name each of its accounts once, by a lower-case word, and say the same of them twice (contract 0.9).
/// - Begin a sign-in for an account it names, or for none of them, at an absolute `https` address; refuse to begin
///   or to finish one, or to sign out, for an account it does not name; and take something that is not the answer of a sign-in for
///   that, leaving every account as it was. A source that answers `timeout` while it asks its service answers
///   otherwise when the same is brought again, after a while (contract 0.10).
/// - Without accounts, answer the same whatever account a call names (contract 0.11). This suite asks a source
///   with accounts for nobody in particular; what such a source does with the account of a call is
///   [`check_account_of_a_call`], which the tests of a source with accounts run beside this.
/// - Search or answer `not-supported` (contract 0.13): what [`check_search`] checks, for a word of the title of an
///   item it lists. It does not say what a search must find, which is the service's.
/// - Answer `not-found` or `not-supported` to a mark of a favourite of an identifier it does not have (contract
///   0.13). The suite marks nothing else, since a mark changes an account; [`check_favourite`] marks an item, for the
///   tests of a source that marks.
pub fn check(source: &mut dyn Source, unknown: &str) {
    let roots = source.roots(None).expect("roots succeeds");
    assert_eq!(
        source.roots(None).expect("roots succeeds twice"),
        roots,
        "roots is stable"
    );
    assert_distinct(&roots, "the roots");

    let mut queue = roots;
    let mut visited = BTreeSet::new();
    let mut titled: Option<String> = None;
    while let Some(item) = queue.pop() {
        if visited.len() == VISIT_LIMIT || !visited.insert(item.external.clone()) {
            continue;
        }
        let id = &item.external;
        assert_eq!(
            source.get(id.clone(), None).as_ref(),
            Ok(&item),
            "`get` describes '{id}' as its listing did"
        );
        if titled.is_none() {
            titled = (item
                .title
                .split(|character: char| !character.is_alphanumeric()))
            .find(|word| !word.is_empty())
            .map(str::to_owned);
        }

        let forms = source
            .forms(id.clone(), None)
            .unwrap_or_else(|error| panic!("forms of '{id}': {error:?}"));
        assert_eq!(
            source.forms(id.clone(), None),
            Ok(forms.clone()),
            "the forms of '{id}' are stable"
        );
        assert_eq!(
            !forms.is_empty(),
            item.playable,
            "'{id}' is playable exactly if it has a form"
        );
        for form in &forms {
            let encoding = match form {
                PlayableForm::HttpStream(stream) => &stream.encoding,
                PlayableForm::LocalFile(file) => &file.encoding,
                PlayableForm::ServiceUri(_) => continue,
            };
            for word in [&encoding.container, &encoding.codec].into_iter().flatten() {
                assert!(
                    crate::is_word(word),
                    "'{id}' names its encoding in words, not '{word}'"
                );
            }
        }

        check_artwork(source, &item);
        check_ancestors(source, &item);

        let children = all_children(source, id, 50);
        assert_distinct(&children, &format!("the children of '{id}'"));
        if !item.has_children {
            assert_eq!(children, [], "'{id}' says it has no children");
        }
        for limit in [1, 2, 3] {
            // Small pages are slow on a long list and prove nothing more than on a short one.
            if children.len() <= 12 {
                assert_eq!(
                    all_children(source, id, limit),
                    children,
                    "'{id}' in pages of {limit}"
                );
            }
        }
        queue.extend(children);
    }

    assert_eq!(
        source.get(unknown.into(), None),
        Err(Error::NotFound),
        "`get` of an unknown identifier"
    );
    assert_eq!(
        source.forms(unknown.into(), None),
        Err(Error::NotFound),
        "`forms` of an unknown identifier"
    );
    assert_eq!(
        source.artwork(unknown.into(), None),
        Err(Error::NotFound),
        "`artwork` of an unknown identifier"
    );
    let page = Page {
        cursor: None,
        limit: 10,
    };
    assert_eq!(
        source.children(unknown.into(), page, None),
        Err(Error::NotFound),
        "`children` of an unknown identifier"
    );
    let marked = source.set_favourite(unknown.into(), true, None);
    assert!(
        matches!(marked, Err(Error::NotFound | Error::NotSupported)),
        "a mark of an unknown identifier as a favourite is `not-found`, or `not-supported` by a source that marks \
         nothing: {marked:?}"
    );
    if let Some(word) = titled {
        check_search(source, &word);
    }
    check_accounts(source);
}

/// Takes a source through a search for `query` (contract 0.13), for nobody in particular.
///
/// What a source must do:
///
/// - Search, or answer `not-supported` to every search.
/// - Page without repeats, with no more items on a page than asked for, a cursor that moves, and an empty page as the
///   last; reach the same items in pages of another size.
/// - Describe an item it finds as `get` describes it, and the same when the search is asked again.
/// - Find only items of the kinds asked for, when it is asked for some.
/// - Find nothing for a query of spaces.
pub fn check_search(source: &mut dyn Source, query: &str) {
    let first = Page {
        cursor: None,
        limit: 10,
    };
    match source.search(query.into(), Vec::new(), first.clone(), None) {
        Err(Error::NotSupported) => {
            assert_eq!(
                source.search("   ".into(), Vec::new(), first, None),
                Err(Error::NotSupported),
                "a source that does not search answers `not-supported` to every search"
            );
            return;
        }
        Err(error) => panic!("search for '{query}': {error:?}"),
        Ok(_) => {}
    }
    let found = all_found(source, query, &[], 10);
    assert_distinct(&found, &format!("what '{query}' found"));
    assert_eq!(
        all_found(source, query, &[], 10),
        found,
        "a search for '{query}' is stable"
    );
    if found.len() <= 12 {
        assert_eq!(
            all_found(source, query, &[], 3),
            found,
            "what '{query}' found, in pages of 3"
        );
    }
    for item in &found {
        let id = &item.external;
        assert_eq!(
            source.get(id.clone(), None).as_ref(),
            Ok(item),
            "`get` describes '{id}' as the search for '{query}' found it"
        );
    }
    if let Some(kind) = found.iter().find_map(|item| item.kind) {
        for item in all_found(source, query, &[kind], 10) {
            assert_eq!(
                item.kind,
                Some(kind),
                "a search for '{query}' among {kind:?} found '{}'",
                item.external
            );
        }
    }
    let nothing = source
        .search("   ".into(), Vec::new(), first, None)
        .unwrap_or_else(|error| panic!("a search for spaces: {error:?}"));
    assert_eq!(
        nothing,
        ItemPage {
            items: Vec::new(),
            next: None
        },
        "a search for spaces finds nothing"
    );
}

/// Everything a search for `query` among `kinds` finds, in pages of `limit`.
fn all_found(
    source: &mut dyn Source,
    query: &str,
    kinds: &[jukelet_plugin_api::types::ItemKind],
    limit: u32,
) -> Vec<Item> {
    let mut found = Vec::new();
    let mut cursor = None;
    loop {
        let page = Page {
            cursor: cursor.clone(),
            limit,
        };
        let answer = source
            .search(query.into(), kinds.to_vec(), page, None)
            .unwrap_or_else(|error| panic!("search for '{query}' at {cursor:?}: {error:?}"));
        assert!(
            answer.items.len() <= limit as usize,
            "a page of what '{query}' found has more than {limit} items"
        );
        assert!(
            !answer.items.is_empty() || answer.next.is_none(),
            "an empty page of what '{query}' found names a next page"
        );
        found.extend(answer.items);
        match answer.next {
            Some(next) => {
                assert_ne!(
                    Some(&next),
                    cursor.as_ref(),
                    "the cursor of a search for '{query}' does not move"
                );
                cursor = Some(next);
            }
            None => return found,
        }
        assert!(found.len() <= 2_000, "what '{query}' found does not end");
    }
}

/// Takes a source that marks favourites through marking `id` for `account` and taking the mark away again (contract
/// 0.13). It changes what the account has at the service while it runs, and leaves `id` unmarked.
///
/// What a source must do:
///
/// - Mark an item it has, and take the mark away; asked for what is so already, change nothing and succeed.
/// - Answer `not-found` for an identifier it does not have (`unknown`).
pub fn check_favourite(source: &mut dyn Source, id: &str, unknown: &str, account: Option<&str>) {
    let whom = || account.map(str::to_owned);
    for favourite in [true, true, false, false] {
        assert_eq!(
            source.set_favourite(id.into(), favourite, whom()),
            Ok(()),
            "'{id}' is marked {favourite} for {account:?}, also when it is so already"
        );
    }
    assert_eq!(
        source.set_favourite(unknown.into(), true, whom()),
        Err(Error::NotFound),
        "an identifier the source does not have is not marked"
    );
}

/// The accounts are named once each, by words, and the same when asked again.
fn check_accounts(source: &mut dyn Source) {
    let accounts = source.accounts().expect("accounts succeeds");
    assert_eq!(
        source.accounts().expect("accounts succeeds twice"),
        accounts,
        "accounts is stable"
    );
    let mut named = BTreeSet::new();
    for state in &accounts {
        let account = &state.account;
        assert!(
            crate::is_word(account),
            "an account is named by a lower-case word, not '{account}'"
        );
        assert!(
            named.insert(account),
            "the account '{account}' is named once"
        );
        assert!(
            state.expires_at.is_none() || state.expires_unknown.is_none(),
            "the source says when the sign-in of '{account}' runs out or why it cannot say, not both"
        );
    }
    check_sign_in(source, &accounts);
    if accounts.is_empty() {
        check_account_of_a_call(source);
    }
}

/// Takes a source through what the contract says of the account of a call (contract 0.11).
///
/// What a source must do:
///
/// - Without accounts, answer the same whatever account a call names.
/// - With accounts, answer `authorisation-needed` to a call for an account that is not signed in or that it does not
///   name, whichever of `roots`, `get`, `children`, `forms`, `artwork`, `search` and `set-favourite` it is (the last
///   two may be `not-supported` by a source that does neither), and list its roots for one that is, the same twice.
/// - Describe an item the same way for every account that can read it: with `get` as the account's roots listed it,
///   and for another account that is signed in as that item or as `not-found`.
pub fn check_account_of_a_call(source: &mut dyn Source) {
    let accounts = &source.accounts().expect("accounts succeeds")[..];
    let stranger = (0..)
        .map(|n| format!("stranger{n}"))
        .find(|stranger| accounts.iter().all(|state| state.account != *stranger))
        .expect("some name is not an account's");
    if accounts.is_empty() {
        assert_eq!(
            source.roots(Some(stranger)),
            source.roots(None),
            "a source without accounts ignores the account of a call"
        );
        return;
    }
    assert_eq!(
        source.roots(Some(stranger.clone())),
        Err(Error::AuthorisationNeeded),
        "an account the source does not name is not signed in"
    );
    // What each account that is signed in has at the top, as the first of them to list it described it.
    let mut seen: Vec<(String, Item)> = Vec::new();
    for state in accounts {
        let account = &state.account;
        let roots = source.roots(Some(account.clone()));
        if !state.authorised {
            assert_eq!(
                roots,
                Err(Error::AuthorisationNeeded),
                "the account '{account}' is not signed in: a call for it needs a sign-in"
            );
            continue;
        }
        let roots = roots.unwrap_or_else(|error| {
            panic!("the account '{account}' is signed in: its roots are listed, not {error:?}")
        });
        assert_eq!(
            source.roots(Some(account.clone())).as_ref(),
            Ok(&roots),
            "the roots of '{account}' are stable"
        );
        for item in roots {
            let id = &item.external;
            assert_eq!(
                source.get(id.clone(), Some(account.clone())).as_ref(),
                Ok(&item),
                "`get` describes '{id}' for '{account}' as its roots did"
            );
            match seen.iter().find(|(_, known)| known.external == *id) {
                Some((other, known)) => assert_eq!(
                    &item, known,
                    "'{id}' is the same for '{account}' as for '{other}'"
                ),
                None => seen.push((account.clone(), item)),
            }
        }
    }
    // Every call that may ask the service is refused for an account that is not signed in or not named, not the
    // roots alone: asked about an item that an account that is signed in has.
    if let Some((_, item)) = seen.first() {
        let out = (accounts.iter())
            .filter(|state| !state.authorised)
            .map(|state| state.account.clone())
            .chain([stranger.clone()]);
        for account in out {
            let id = || item.external.clone();
            let whom = || Some(account.clone());
            let first = Page {
                cursor: None,
                limit: 1,
            };
            let refused = [
                ("get", source.get(id(), whom()).err()),
                ("children", source.children(id(), first, whom()).err()),
                ("forms", source.forms(id(), whom()).err()),
                ("artwork", source.artwork(id(), whom()).err()),
            ];
            for (call, answer) in refused {
                assert_eq!(
                    answer,
                    Some(Error::AuthorisationNeeded),
                    "`{call}` of '{}' for '{account}', which is not signed in, needs a sign-in",
                    item.external
                );
            }
            // A search and a mark need the sign-in too, unless the source does neither (contract 0.13).
            let first = Page {
                cursor: None,
                limit: 1,
            };
            let refused = [
                (
                    "search",
                    source
                        .search(item.title.clone(), Vec::new(), first, whom())
                        .err(),
                ),
                (
                    "set-favourite",
                    source.set_favourite(id(), true, whom()).err(),
                ),
            ];
            for (call, answer) in refused {
                assert!(
                    matches!(
                        answer,
                        Some(Error::AuthorisationNeeded | Error::NotSupported)
                    ),
                    "`{call}` for '{account}', which is not signed in, needs a sign-in: {answer:?}"
                );
            }
        }
    }
    for state in accounts.iter().filter(|state| state.authorised) {
        let account = &state.account;
        for (other, item) in &seen {
            let id = &item.external;
            match source.get(id.clone(), Some(account.clone())) {
                Err(Error::NotFound) => {}
                described => assert_eq!(
                    described.as_ref(),
                    Ok(item),
                    "'{id}' of '{other}' is for '{account}' the same item or `not-found`"
                ),
            }
        }
    }
}

/// The state the suite gives the sign-ins it begins, as a host makes one: letters, digits, `-`, `_` and `.`.
const STATE: &str = "Made-up_state.aHR0cDovLzE5Mi4wLjIuNw";

/// How many times the same is brought back to a source that answers `timeout`, and how long is waited between
/// two: longer than this no source lets a person wait for "that is not the answer".
const TRIES: u32 = 300;
const BETWEEN: std::time::Duration = std::time::Duration::from_millis(10);

/// What the source answers to what is brought back for a sign-in, once it answers: while it says `timeout`, that
/// it is asking its service, the same is brought again, as the host does.
fn settled(source: &mut dyn Source, account: &str, input: &str) -> Result<SignedIn, AuthError> {
    for _ in 0..TRIES {
        match source.continue_auth(account.to_owned(), input.to_owned()) {
            Err(AuthError::Failed(Error::Timeout)) => std::thread::sleep(BETWEEN),
            answer => return answer,
        }
    }
    panic!(
        "the sign-in of '{account}' is still answered `timeout` after the same was brought back {TRIES} times: a \
         source answers once its service has, or says that it cannot be reached"
    );
}

/// A sign-in is begun for the source's own accounts only, and what is not its answer signs nobody in.
fn check_sign_in(source: &mut dyn Source, accounts: &[AccountState]) {
    let stranger = (0..)
        .map(|number| format!("no-such-account-{number}"))
        .find(|name| !accounts.iter().any(|state| state.account == *name))
        .expect("a name that no account has");
    let begun = source.begin_auth(stranger.clone(), STATE.into());
    assert!(
        matches!(begun, Err(Error::NotFound | Error::NotSupported)),
        "a sign-in of an account the source does not name is not begun: {begun:?}"
    );
    let finished = settled(source, &stranger, "anything");
    assert!(
        matches!(
            finished,
            Err(AuthError::Failed(Error::NotFound | Error::NotSupported))
        ),
        "a sign-in of an account the source does not name is not finished: {finished:?}"
    );
    let ended = source.end_auth(stranger.clone());
    assert!(
        matches!(ended, Err(Error::NotFound | Error::NotSupported)),
        "an account the source does not name is not signed out: {ended:?}"
    );
    let mut begins = None;
    for state in accounts {
        let account = &state.account;
        let begun = match source.begin_auth(account.clone(), STATE.into()) {
            Ok(begun) => begun,
            Err(Error::NotSupported) => {
                assert_ne!(
                    begins,
                    Some(true),
                    "a source begins a sign-in for each of its accounts or for none: not for '{account}'"
                );
                begins = Some(false);
                continue;
            }
            Err(error) => panic!("begin a sign-in of '{account}': {error:?}"),
        };
        assert_ne!(
            begins,
            Some(false),
            "a source begins a sign-in for each of its accounts or for none: for '{account}'"
        );
        begins = Some(true);
        // What a person signs in at is reached over `https` only: whoever listens on the way would see the sign-in.
        assert!(
            (begun.open.strip_prefix("https://"))
                .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
                && !begun.open.contains(char::is_whitespace),
            "the sign-in of '{account}' is begun at an absolute `https` address, not '{}'",
            begun.open
        );
        // The service gives the state back with its answer, by which the host knows the sign-in it is for.
        assert!(
            begun.open.contains(STATE),
            "the address of the sign-in of '{account}' carries the state the host gave, '{STATE}': '{}'",
            begun.open
        );
        let finished = settled(source, account, "");
        assert!(
            matches!(finished, Err(AuthError::NotTheAnswer(_))),
            "nothing brought back is not the answer of the sign-in of '{account}': {finished:?}"
        );
    }
    assert_eq!(
        source.accounts().as_deref(),
        Ok(accounts),
        "a sign-in that was not finished leaves every account as it was"
    );
    // The address the service sends a browser back to is the one the household registers with its app there.
    let redirect = source.redirect_address();
    match begins {
        Some(true) => assert!(
            redirect.as_ref().is_ok_and(|redirect| {
                redirect.as_deref().is_some_and(|address| {
                    ["https://", "http://"].iter().any(|scheme| {
                        address
                            .strip_prefix(scheme)
                            .is_some_and(|rest| !rest.is_empty())
                    }) && !address.contains(char::is_whitespace)
                })
            }),
            "a source that begins sign-ins names the absolute address its service sends a browser back to: \
             {redirect:?}"
        ),
        Some(false) | None => assert_eq!(
            redirect,
            Ok(None),
            "a source that begins no sign-in names no address to send a browser back to"
        ),
    }
}

/// The containers the item is inside are items of the source that can be opened.
fn check_ancestors(source: &mut dyn Source, item: &Item) {
    let id = &item.external;
    let mut named = BTreeSet::new();
    for ancestor in &item.ancestors {
        assert!(ancestor != id, "'{id}' is not inside itself");
        assert!(
            named.insert(ancestor),
            "'{id}' names '{ancestor}' once among its ancestors"
        );
        let container = source.get(ancestor.clone(), None).unwrap_or_else(|error| {
            panic!("'{id}' is inside '{ancestor}', which `get` describes: {error:?}")
        });
        assert!(
            container.has_children,
            "'{ancestor}', which '{id}' is inside, can be opened"
        );
    }
}

/// The item's artwork is where it says.
fn check_artwork(source: &mut dyn Source, item: &Item) {
    let id = &item.external;
    let picture = source.artwork(id.clone(), None);
    match &item.artwork {
        Some(Artwork::FromSource) => {
            let picture = picture.unwrap_or_else(|error| {
                panic!("the artwork of '{id}' is from the source: {error:?}")
            });
            assert!(
                ["image/png", "image/jpeg"].contains(&picture.media_type.as_str()),
                "the artwork of '{id}' is a PNG or a JPEG picture, not '{}'",
                picture.media_type
            );
            assert!(!picture.bytes.is_empty(), "the artwork of '{id}' is empty");
            assert_eq!(
                source.artwork(id.clone(), None),
                Ok(picture),
                "the artwork of '{id}' is stable"
            );
        }
        Some(Artwork::Url(url)) => {
            let absolute = ["http://", "https://"].iter().any(|scheme| {
                url.strip_prefix(scheme)
                    .is_some_and(|rest| !rest.is_empty())
            });
            assert!(
                absolute,
                "the artwork of '{id}' is at an http or https address, not '{url}'"
            );
            assert_eq!(
                picture,
                Err(Error::NotFound),
                "'{id}' has no artwork to hand over"
            );
        }
        None => assert_eq!(
            picture,
            Err(Error::NotFound),
            "'{id}' has no artwork to hand over"
        ),
    }
}

/// Every child of `id`, fetched in pages of `limit`.
fn all_children(source: &mut dyn Source, id: &str, limit: u32) -> Vec<Item> {
    let mut children = Vec::new();
    let mut cursor = None;
    loop {
        let page = Page {
            cursor: cursor.clone(),
            limit,
        };
        let answer = source
            .children(id.into(), page, None)
            .unwrap_or_else(|error| panic!("children of '{id}' at {cursor:?}: {error:?}"));
        assert!(
            answer.items.len() <= limit as usize,
            "a page of '{id}' has more than {limit} items"
        );
        assert!(
            !answer.items.is_empty() || answer.next.is_none(),
            "an empty page of '{id}' names a next page"
        );
        children.extend(answer.items);
        match answer.next {
            Some(next) => {
                assert_ne!(
                    Some(&next),
                    cursor.as_ref(),
                    "the cursor of '{id}' does not move"
                );
                cursor = Some(next);
            }
            None => return children,
        }
        assert!(
            children.len() <= 10_000,
            "the children of '{id}' do not end"
        );
    }
}

fn assert_distinct(items: &[Item], what: &str) {
    let identifiers: BTreeSet<&str> = items.iter().map(|item| item.external.as_str()).collect();
    assert_eq!(
        identifiers.len(),
        items.len(),
        "{what} contain an identifier twice"
    );
}
