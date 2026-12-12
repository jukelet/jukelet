//! The contract suites refuse plugins that break the contract. Each test wraps a simulator, breaks one rule and
//! expects the suite to say which.

use jukelet_plugin_api::api::Kind;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{
    AcceptedForms, Device as OutputDevice, Foreign, NowPlaying, Output, PlayRequest, Position,
    Transport,
};
use jukelet_plugin_api::source::{AccountState, Source};
use jukelet_plugin_api::surface::{Device as SurfaceDevice, Image, KeyGrid, Surface};
use jukelet_plugin_api::tree_provider::Node as TreeNode;
use jukelet_plugin_api::tree_provider::{NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    Encoding, Error, ExternalId, HttpStream, Item, ItemPage, LocalFile, Page, Picture, PlayableForm,
};
use jukelet_plugin_simulators::{Node, SimulatedOutput, SimulatedSource, VirtualSurface};
use jukelet_sdk::{Recorder, Reported, output, source, surface, tree};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn file(path: &str) -> PlayableForm {
    PlayableForm::LocalFile(LocalFile {
        path: path.into(),
        encoding: Encoding::default(),
    })
}

// --- Sources ----------------------------------------------------------------------------------------------

/// What a broken source gets wrong.
#[derive(Clone, Copy, PartialEq)]
enum SourceFault {
    RenamesOnGet,
    IgnoresTheCursor,
    PlayableWithoutForms,
    KnowsEverything,
    LosesTheArtwork,
    ShoutsItsCodec,
    PutsItemsInAnUnknownFolder,
    NamesAnAccountTwice,
    SignsInWithNothing,
    SignsInOverHttp,
    NeverAnswersASignIn,
    LeavesOutTheState,
    SaysADayItDoesNotKnow,
    AnswersForAnyAccount,
    RenamesForAnAccount,
    ListsForAnyAccount,
    FindsBeyondItsKinds,
    RenamesWhatItFinds,
    MarksTheUnknown,
    NamesNoRedirect,
}

/// An item inside something besides what it is inside, which the source does not have.
fn misplaced(mut item: Item) -> Item {
    if !item.ancestors.is_empty() {
        item.ancestors.push("nowhere".into());
    }
    item
}

struct BrokenSource {
    inner: SimulatedSource,
    fault: SourceFault,
}

fn broken_source(fault: SourceFault) -> BrokenSource {
    let tracks = (1..=4)
        .map(|n| Node::track(&format!("t{n}"), &format!("Track {n}"), file("a.mp3")))
        .collect();
    let cover = Picture {
        media_type: "image/png".into(),
        bytes: vec![0x89, b'P', b'N', b'G'],
    };
    let inner = SimulatedSource::new(vec![
        Node::folder("album", "Album", tracks).with_picture(cover),
    ]);
    let inner = match fault {
        SourceFault::RenamesForAnAccount
        | SourceFault::ListsForAnyAccount
        | SourceFault::NamesNoRedirect => {
            inner.with_accounts(jukelet_plugin_simulators::Accounts::signed_in(&[
                "family", "kids",
            ]))
        }
        _ => inner,
    };
    BrokenSource { inner, fault }
}

impl BrokenSource {
    /// The account a call is taken to be for.
    fn asked_for(&self, account: Option<String>) -> Option<String> {
        match self.fault {
            SourceFault::AnswersForAnyAccount => None,
            _ => account,
        }
    }

    /// An item as the source describes it for an account.
    fn renamed(&self, item: Item, account: &Option<String>) -> Item {
        match (self.fault, account.as_deref()) {
            (SourceFault::RenamesForAnAccount, Some("kids")) => Item {
                title: item.title.to_uppercase(),
                ..item
            },
            _ => item,
        }
    }
}

impl Source for BrokenSource {
    fn roots(
        &mut self,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Item>, Error> {
        let account = self.asked_for(account);
        let roots = Source::roots(&mut self.inner, account.clone())?;
        Ok(roots
            .into_iter()
            .map(|item| self.renamed(item, &account))
            .collect())
    }

    fn get(
        &mut self,
        id: ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Item, Error> {
        let account = self.asked_for(account);
        match (self.fault, self.inner.get(id.clone(), account.clone())) {
            (SourceFault::PutsItemsInAnUnknownFolder, Ok(item)) => Ok(misplaced(item)),
            (SourceFault::RenamesOnGet, Ok(item)) => Ok(Item {
                title: item.title.to_uppercase(),
                ..item
            }),
            (SourceFault::KnowsEverything, Err(_)) => Ok(Item {
                external: id,
                title: "?".into(),
                subtitle: None,
                duration_ms: None,
                artwork: None,
                playable: false,
                has_children: false,
                kind: None,
                number: None,
                released: None,
                ancestors: Vec::new(),
                policy: Default::default(),
                cache_for: None,
            }),
            (_, answer) => answer.map(|item| self.renamed(item, &account)),
        }
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        let account = match self.fault {
            SourceFault::ListsForAnyAccount => None,
            _ => self.asked_for(account),
        };
        let page = match self.fault {
            SourceFault::IgnoresTheCursor => Page {
                cursor: None,
                ..page
            },
            _ => page,
        };
        let mut children = self.inner.children(id, page, account.clone())?;
        if self.fault == SourceFault::PutsItemsInAnUnknownFolder {
            children.items = children.items.into_iter().map(misplaced).collect();
        }
        Ok(children)
    }

    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        let account = self.asked_for(account);
        match self.fault {
            SourceFault::PlayableWithoutForms => {
                self.inner.forms(id, account.clone()).map(|_| Vec::new())
            }
            SourceFault::ShoutsItsCodec => self.inner.forms(id, account.clone()).map(|forms| {
                let shout = |form| match form {
                    PlayableForm::LocalFile(file) => PlayableForm::LocalFile(LocalFile {
                        encoding: Encoding {
                            container: Some("MP3".into()),
                            codec: None,
                        },
                        ..file
                    }),
                    other => other,
                };
                forms.into_iter().map(shout).collect()
            }),
            _ => self.inner.forms(id, account.clone()),
        }
    }

    fn artwork(
        &mut self,
        id: ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Picture, Error> {
        let account = self.asked_for(account);
        match self.fault {
            SourceFault::LosesTheArtwork => Err(Error::NotFound),
            _ => self.inner.artwork(id, account.clone()),
        }
    }

    fn search(
        &mut self,
        query: String,
        kinds: Vec<jukelet_plugin_api::types::ItemKind>,
        page: Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        let account = self.asked_for(account);
        // Asked for some kinds, it answers with what it has of the others.
        let (query, kinds) = match self.fault {
            SourceFault::FindsBeyondItsKinds if !kinds.is_empty() => ("Track".into(), Vec::new()),
            _ => (query, kinds),
        };
        let mut found = self.inner.search(query, kinds, page, account)?;
        if self.fault == SourceFault::RenamesWhatItFinds {
            for item in &mut found.items {
                item.title = item.title.to_uppercase();
            }
        }
        Ok(found)
    }

    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<(), Error> {
        let account = self.asked_for(account);
        match self.fault {
            SourceFault::MarksTheUnknown => Ok(()),
            _ => self.inner.set_favourite(id, favourite, account),
        }
    }

    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        let kids = |authorised| AccountState {
            account: "kids".into(),
            authorised,
            expires_at: None,
            not_kept: None,
            expires_unknown: None,
        };
        match self.fault {
            SourceFault::NamesAnAccountTwice => Ok(vec![kids(true), kids(false)]),
            SourceFault::SaysADayItDoesNotKnow => Ok(vec![AccountState {
                expires_at: Some(1_800_000_000),
                expires_unknown: Some("made up".into()),
                ..kids(true)
            }]),
            SourceFault::SignsInWithNothing
            | SourceFault::SignsInOverHttp
            | SourceFault::NeverAnswersASignIn
            | SourceFault::LeavesOutTheState
            | SourceFault::AnswersForAnyAccount => Ok(vec![kids(false)]),
            _ => self.inner.accounts(),
        }
    }

    fn redirect_address(&mut self) -> Result<Option<String>, Error> {
        match self.fault {
            SourceFault::NamesNoRedirect => Ok(None),
            _ => self.inner.redirect_address(),
        }
    }

    fn begin_auth(
        &mut self,
        account: String,
        state: String,
    ) -> Result<jukelet_plugin_api::source::AuthBegun, Error> {
        match self.fault {
            SourceFault::SignsInWithNothing
            | SourceFault::SignsInOverHttp
            | SourceFault::NeverAnswersASignIn
            | SourceFault::LeavesOutTheState
                if account == "kids" =>
            {
                let scheme = match self.fault {
                    SourceFault::SignsInOverHttp => "http",
                    _ => "https",
                };
                let state = match self.fault {
                    SourceFault::LeavesOutTheState => String::new(),
                    _ => state,
                };
                Ok(jukelet_plugin_api::source::AuthBegun {
                    open: format!("{scheme}://sign-in.example/?state={state}"),
                    bring_back: jukelet_plugin_api::source::BringBack::RedirectedAddress,
                })
            }
            _ => self.inner.begin_auth(account, state),
        }
    }

    fn continue_auth(
        &mut self,
        account: String,
        input: String,
    ) -> Result<jukelet_plugin_api::source::SignedIn, jukelet_plugin_api::source::AuthError> {
        match self.fault {
            SourceFault::SignsInWithNothing if account == "kids" => {
                Ok(jukelet_plugin_api::source::SignedIn { who: None })
            }
            SourceFault::NeverAnswersASignIn if account == "kids" => Err(
                jukelet_plugin_api::source::AuthError::Failed(Error::Timeout),
            ),
            _ => self.inner.continue_auth(account, input),
        }
    }
}

#[test]
#[should_panic(expected = "a search for 'Album' among Folder found 't")]
fn a_source_that_finds_beyond_the_kinds_asked_for() {
    source::check(
        &mut broken_source(SourceFault::FindsBeyondItsKinds),
        "nothing",
    );
}

#[test]
#[should_panic(expected = "`get` describes 'album' as the search for 'Album' found it")]
fn a_source_that_describes_what_it_finds_otherwise() {
    source::check(
        &mut broken_source(SourceFault::RenamesWhatItFinds),
        "nothing",
    );
}

#[test]
#[should_panic(expected = "a mark of an unknown identifier as a favourite is `not-found`")]
fn a_source_that_marks_what_it_does_not_have() {
    source::check(&mut broken_source(SourceFault::MarksTheUnknown), "nothing");
}

#[test]
#[should_panic(expected = "nothing brought back is not the answer of the sign-in of 'kids'")]
fn a_source_that_signs_in_with_nothing() {
    source::check(
        &mut broken_source(SourceFault::SignsInWithNothing),
        "nothing",
    );
}

#[test]
#[should_panic(
    expected = "a source that begins sign-ins names the absolute address its service sends"
)]
fn a_source_that_names_no_address_to_come_back_to() {
    source::check(&mut broken_source(SourceFault::NamesNoRedirect), "nothing");
}

#[test]
#[should_panic(expected = "carries the state the host gave")]
fn a_source_that_leaves_out_the_state() {
    source::check(
        &mut broken_source(SourceFault::LeavesOutTheState),
        "nothing",
    );
}

#[test]
#[should_panic(expected = "is begun at an absolute `https` address, not 'http://sign-in.example/")]
fn a_source_that_signs_in_over_http() {
    source::check(&mut broken_source(SourceFault::SignsInOverHttp), "nothing");
}

#[test]
#[should_panic(
    expected = "says when the sign-in of 'kids' runs out or why it cannot say, not both"
)]
fn a_source_that_says_a_day_it_does_not_know() {
    source::check(
        &mut broken_source(SourceFault::SaysADayItDoesNotKnow),
        "nothing",
    );
}

#[test]
#[should_panic(expected = "is still answered `timeout` after the same was brought back")]
fn a_source_that_never_answers_a_sign_in() {
    source::check(
        &mut broken_source(SourceFault::NeverAnswersASignIn),
        "nothing",
    );
}

#[test]
#[should_panic(expected = "an account the source does not name is not signed in")]
fn a_source_that_answers_whatever_account_a_call_names() {
    source::check_account_of_a_call(&mut broken_source(SourceFault::AnswersForAnyAccount));
}

#[test]
#[should_panic(expected = "'album' is the same for 'kids' as for 'family'")]
fn a_source_that_describes_an_item_by_the_account() {
    source::check_account_of_a_call(&mut broken_source(SourceFault::RenamesForAnAccount));
}

#[test]
#[should_panic(expected = "`get` describes 'album' as its listing did")]
fn a_source_that_describes_an_item_two_ways() {
    source::check(&mut broken_source(SourceFault::RenamesOnGet), "nothing");
}

#[test]
#[should_panic(expected = "the cursor of 'album' does not move")]
fn a_source_that_pages_in_circles() {
    source::check(&mut broken_source(SourceFault::IgnoresTheCursor), "nothing");
}

#[test]
#[should_panic(expected = "'t4' is playable exactly if it has a form")]
fn a_source_with_a_playable_item_that_cannot_be_played() {
    source::check(
        &mut broken_source(SourceFault::PlayableWithoutForms),
        "nothing",
    );
}

#[test]
#[should_panic(expected = "`get` of an unknown identifier")]
fn a_source_that_never_says_not_found() {
    source::check(&mut broken_source(SourceFault::KnowsEverything), "nothing");
}

#[test]
#[should_panic(expected = "names its encoding in words, not 'MP3'")]
fn a_source_that_names_an_encoding_in_capitals() {
    source::check(&mut broken_source(SourceFault::ShoutsItsCodec), "nothing");
}

#[test]
#[should_panic(expected = "'t4' is inside 'nowhere', which `get` describes: NotFound")]
fn a_source_that_puts_an_item_in_a_folder_it_does_not_have() {
    source::check(
        &mut broken_source(SourceFault::PutsItemsInAnUnknownFolder),
        "nothing",
    );
}

#[test]
#[should_panic(expected = "the artwork of 'album' is from the source: NotFound")]
fn a_source_that_cannot_hand_over_the_artwork_it_names() {
    source::check(&mut broken_source(SourceFault::LosesTheArtwork), "nothing");
}

#[test]
#[should_panic(expected = "the account 'kids' is named once")]
fn a_source_that_names_an_account_twice() {
    source::check(
        &mut broken_source(SourceFault::NamesAnAccountTwice),
        "nothing",
    );
}

// --- Trees ------------------------------------------------------------------------------------------------

/// What a broken tree gets wrong.
#[derive(Clone, Copy, PartialEq)]
enum TreeFault {
    /// Its child nodes start again at every page.
    RepeatsItsNodes,
    /// Its search gives every entry, whatever the prefix.
    FindsEverything,
    /// It answers an unknown key with an empty page.
    KnowsEveryKey,
}

struct BrokenTree {
    inner: SimulatedSource,
    fault: TreeFault,
}

fn broken_tree(fault: TreeFault) -> BrokenTree {
    let tracks = |prefix: &str| {
        (1..=3)
            .map(|n| {
                Node::track(
                    &format!("{prefix}{n}"),
                    &format!("Track {n}"),
                    file("a.mp3"),
                )
            })
            .collect()
    };
    let shelves = (1..=3)
        .map(|n| {
            Node::folder(
                &format!("shelf{n}"),
                &format!("Shelf {n}"),
                tracks(&format!("s{n}/")),
            )
        })
        .collect::<Vec<_>>();
    let mut inside = shelves;
    inside.push(Node::track("bookworm", "Mól książkowy", file("b.mp3")));
    inside.push(Node::track("zebra", "Zebra", file("z.mp3")));
    BrokenTree {
        inner: SimulatedSource::new(vec![Node::folder("library", "Library", inside)]),
        fault,
    }
}

impl Source for BrokenTree {
    fn roots(
        &mut self,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Item>, Error> {
        Source::roots(&mut self.inner, account.clone())
    }
    fn get(
        &mut self,
        id: ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Item, Error> {
        self.inner.get(id, account.clone())
    }
    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.inner.children(id, page, account.clone())
    }
    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.inner.forms(id, account.clone())
    }
    fn artwork(
        &mut self,
        id: ExternalId,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Picture, Error> {
        self.inner.artwork(id, account.clone())
    }
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}

impl TreeProvider for BrokenTree {
    fn roots(
        &mut self,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<TreeNode>, Error> {
        TreeProvider::roots(&mut self.inner, account.clone())
    }
    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<NodePage, Error> {
        match self.fault {
            TreeFault::RepeatsItsNodes => self.inner.child_nodes(
                key,
                Page {
                    cursor: None,
                    ..page
                },
                None,
            ),
            TreeFault::KnowsEveryKey
                if self
                    .inner
                    .child_nodes(key.clone(), page.clone(), account.clone())
                    .is_err() =>
            {
                Ok(NodePage {
                    nodes: Vec::new(),
                    next: None,
                })
            }
            _ => self.inner.child_nodes(key, page, account.clone()),
        }
    }
    fn entries(
        &mut self,
        key: String,
        page: Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.inner.entries(key, page, account.clone())
    }
    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
        account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        match self.fault {
            TreeFault::FindsEverything => self.inner.entries(key, page, account.clone()),
            _ => self
                .inner
                .entries_by_prefix(key, prefix, page, account.clone()),
        }
    }
}

#[test]
#[should_panic(expected = "the cursor of the child nodes of 'library' does not move")]
fn a_tree_that_pages_its_nodes_in_circles() {
    tree::check(&mut broken_tree(TreeFault::RepeatsItsNodes), "nothing");
}

#[test]
#[should_panic(expected = "are those with a word starting with it")]
fn a_tree_whose_search_finds_everything() {
    tree::check(&mut broken_tree(TreeFault::FindsEverything), "nothing");
}

#[test]
#[should_panic(expected = "`child-nodes` of an unknown key")]
fn a_tree_that_never_says_not_found() {
    tree::check(&mut broken_tree(TreeFault::KnowsEveryKey), "nothing");
}

// --- Outputs ----------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum OutputFault {
    ForgetsTheRequestNumber,
    NeverStarts,
    PlaysAnything,
    KeepsSilentAboutStopping,
    KeepsSilentAboutTheVolume,
    PositionsTheWrongRequest,
    TagsWhatOthersPlay,
    KeepsSilentWhenTakenOver,
    ReportsOthersWhileItPlays,
    KeepsSilentAboutPausingOthers,
    StopsOthers,
    OwnsAnAccountOfAServiceItDoesNotPlay,
    HidesItsGroups,
    KeepsSilentAboutGroups,
    SpeaksForTheMember,
    LeavesItsMembersBehind,
    KeepsSilentAboutASplit,
    KeepsSilentAboutAMemberLeaving,
    KeepsSilentAboutAJoinToAMember,
    KeepsSilentAboutMembersBroughtAlong,
    KeepsSilentAboutGroupsMadeElsewhere,
    KeepsSilentAboutAHandOver,
    StopsARequestHandedOver,
    KeepsAVanishedCoordinator,
    SetsTheGroupsVolume,
}

impl OutputFault {
    /// Whether the fault is in the groups, for which the broken output has three speakers that group.
    fn of_groups(self) -> bool {
        matches!(
            self,
            Self::HidesItsGroups
                | Self::KeepsSilentAboutGroups
                | Self::SpeaksForTheMember
                | Self::LeavesItsMembersBehind
                | Self::KeepsSilentAboutASplit
                | Self::KeepsSilentAboutAMemberLeaving
                | Self::KeepsSilentAboutAJoinToAMember
                | Self::KeepsSilentAboutMembersBroughtAlong
                | Self::KeepsSilentAboutGroupsMadeElsewhere
                | Self::KeepsSilentAboutAHandOver
                | Self::StopsARequestHandedOver
                | Self::KeepsAVanishedCoordinator
                | Self::SetsTheGroupsVolume
        )
    }
}

/// A host in front of the recorder that lets a broken output misreport. While `hushed`, it passes no change of the
/// groups on.
struct Meddling {
    host: Recorder,
    fault: OutputFault,
    hushed: Arc<AtomicBool>,
}

impl HostEvents for Meddling {
    fn devices_changed(&mut self) {
        if self.fault != OutputFault::KeepsSilentAboutGroups && !self.hushed.load(Ordering::Relaxed)
        {
            self.host.devices_changed();
        }
    }

    fn key_down(&mut self, device: String, row: u8, column: u8) {
        self.host.key_down(device, row, column);
    }

    fn key_up(&mut self, device: String, row: u8, column: u8) {
        self.host.key_up(device, row, column);
    }

    fn transport_changed(&mut self, device: String, play: u64, state: Transport) {
        match (self.fault, state) {
            (OutputFault::ForgetsTheRequestNumber, _) => {
                self.host.transport_changed(device, 0, state)
            }
            (OutputFault::NeverStarts, Transport::Playing) => {}
            (OutputFault::KeepsSilentAboutStopping, Transport::Stopped) => {}
            // It says that someone else plays while its own request does.
            (OutputFault::ReportsOthersWhileItPlays, Transport::Playing) => {
                self.host.transport_changed(device.clone(), play, state);
                let foreign = Foreign {
                    state,
                    metadata: NowPlaying::default(),
                    position: None,
                };
                self.host.foreign_changed(device, Some(foreign));
            }
            _ => self.host.transport_changed(device, play, state),
        }
    }

    fn position_changed(&mut self, device: String, play: u64, position: Position) {
        match self.fault {
            OutputFault::PositionsTheWrongRequest => {
                self.host.position_changed(device, 0, position)
            }
            _ => self.host.position_changed(device, play, position),
        }
    }

    fn metadata_changed(&mut self, device: String, play: u64, metadata: NowPlaying) {
        self.host.metadata_changed(device, play, metadata);
    }

    fn volume_changed(&mut self, device: String, percent: u8) {
        if self.fault != OutputFault::KeepsSilentAboutTheVolume {
            self.host.volume_changed(device, percent);
        }
    }

    fn foreign_changed(&mut self, device: String, playing: Option<Foreign>) {
        let paused = (playing.as_ref()).is_some_and(|foreign| foreign.state == Transport::Paused);
        if !(paused && self.fault == OutputFault::KeepsSilentAboutPausingOthers) {
            self.host.foreign_changed(device, playing);
        }
    }
}

struct BrokenOutput {
    inner: SimulatedOutput,
    host: Recorder,
    fault: OutputFault,
    hushed: Arc<AtomicBool>,
    /// A coordinator that went away, and the members that named it.
    vanished: Option<(String, Vec<String>)>,
}

fn broken_output(fault: OutputFault) -> BrokenOutput {
    let host = Recorder::new();
    let accepts = AcceptedForms {
        http_schemes: vec!["http".into()],
        // It says that it plays a service with an account of its own that it does not say it plays.
        own_accounts: match fault {
            OutputFault::OwnsAnAccountOfAServiceItDoesNotPlay => vec!["spotify".into()],
            _ => Vec::new(),
        },
        ..AcceptedForms::default()
    };
    // An output whose groups are broken has three speakers that group; any other has one that groups nothing.
    let groups = fault.of_groups();
    let device = |id: &str| OutputDevice {
        id: id.into(),
        name: id.to_uppercase(),
        accepts: accepts.clone(),
        volume: true,
        announce: Default::default(),
        grouping: groups,
        coordinator: None,
    };
    let devices = match groups {
        true => vec![device("speaker"), device("other"), device("third")],
        false => vec![device("speaker")],
    };
    let hushed = Arc::new(AtomicBool::new(false));
    let meddling = Meddling {
        host: host.clone(),
        fault,
        hushed: hushed.clone(),
    };
    let mut inner = SimulatedOutput::new(devices, Box::new(meddling));
    // The output suite meets a group only where there is one when it starts.
    if fault == OutputFault::SetsTheGroupsVolume {
        inner.join_elsewhere("other", "speaker").unwrap();
        host.take();
    }
    BrokenOutput {
        inner,
        host,
        fault,
        hushed,
        vanished: None,
    }
}

impl BrokenOutput {
    /// The coordinator of the group the device is a member of, if it is one.
    fn coordinator_of(&mut self, device: &str) -> Option<String> {
        let devices = self.inner.devices().ok()?;
        let device = devices.into_iter().find(|listed| listed.id == device)?;
        device.coordinator
    }

    /// Whether some device names this one as its coordinator.
    fn coordinates(&mut self, device: &str) -> bool {
        let devices = self.inner.devices().unwrap_or_default();
        (devices.iter()).any(|listed| listed.coordinator.as_deref() == Some(device))
    }

    /// Does what `act` does, passing no change of the groups on if `hush`.
    fn hushed_if<T>(&mut self, hush: bool, act: impl FnOnce(&mut Self) -> T) -> T {
        self.hushed.store(hush, Ordering::Relaxed);
        let answer = act(self);
        self.hushed.store(false, Ordering::Relaxed);
        answer
    }
}

impl Output for BrokenOutput {
    fn devices(&mut self) -> Result<Vec<OutputDevice>, Error> {
        let mut devices = self.inner.devices()?;
        // It joins and leaves groups, but never says which.
        if self.fault == OutputFault::HidesItsGroups {
            for device in &mut devices {
                device.coordinator = None;
            }
        }
        // Its members name a coordinator that went away.
        if let Some((gone, members)) = &self.vanished {
            for device in devices
                .iter_mut()
                .filter(|device| members.contains(&device.id))
            {
                device.coordinator = Some(gone.clone());
            }
        }
        Ok(devices)
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        match (self.fault, self.inner.play(device, request)) {
            (OutputFault::PlaysAnything, Err(Error::NotSupported)) => Ok(()),
            (_, answer) => answer,
        }
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        // It ends what someone else plays as well.
        if self.fault == OutputFault::StopsOthers && self.inner.foreign(&device).is_some() {
            self.inner.end_elsewhere(&device);
        }
        self.inner.stop(device)
    }

    fn pause(&mut self, device: String) -> Result<(), Error> {
        let coordinator = self.coordinator_of(&device);
        let answer = self.inner.pause(device.clone());
        // It says that the member paused, besides its coordinator.
        if self.fault == OutputFault::SpeaksForTheMember
            && let Some((play, _)) = coordinator.and_then(|of| self.inner.current(&of))
        {
            (self.host.clone()).transport_changed(device, play, Transport::Paused);
        }
        answer
    }

    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.inner.resume(device)
    }

    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.inner.volume(device)
    }

    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        // It sets the group's volume for a member, as the coordinator's.
        let device = match self.fault {
            OutputFault::SetsTheGroupsVolume => self.coordinator_of(&device).unwrap_or(device),
            _ => device,
        };
        self.inner.set_volume(device, percent)
    }

    fn join(&mut self, device: String, coordinator: String) -> Result<(), Error> {
        let to_a_member = self.coordinator_of(&coordinator).is_some();
        let with_members = self.coordinates(&device);
        let hush = match self.fault {
            OutputFault::KeepsSilentAboutAJoinToAMember => to_a_member,
            OutputFault::KeepsSilentAboutMembersBroughtAlong => with_members,
            _ => false,
        };
        self.hushed_if(hush, |output| output.inner.join(device, coordinator))
    }

    fn leave(&mut self, device: String) -> Result<(), Error> {
        let member = self.coordinator_of(&device).is_some();
        // A coordinator says that its group changed, and keeps its members.
        if self.fault == OutputFault::LeavesItsMembersBehind && !member {
            self.host.clone().devices_changed();
            return Ok(());
        }
        let hush = match self.fault {
            OutputFault::KeepsSilentAboutASplit => !member,
            OutputFault::KeepsSilentAboutAMemberLeaving => member,
            _ => false,
        };
        self.hushed_if(hush, |output| output.inner.leave(device))
    }
}

impl output::Harness for BrokenOutput {
    fn output(&mut self) -> &mut dyn Output {
        self
    }

    fn reported(&mut self) -> Vec<Reported> {
        self.host.take()
    }

    fn settle(&mut self) {
        while self.inner.tick() {}
    }

    fn playable(&mut self, _: &OutputDevice) -> PlayableForm {
        PlayableForm::HttpStream(HttpStream {
            url: "http://stream.example/radio.mp3".into(),
            encoding: Encoding::default(),
            live: false,
        })
    }

    fn unacceptable(&mut self, _: &OutputDevice) -> Option<PlayableForm> {
        Some(file("a.mp3"))
    }

    fn take_over(&mut self, device: &OutputDevice) -> bool {
        match self.fault {
            // It takes what the other plays for the last request it was handed.
            OutputFault::TagsWhatOthersPlay => {
                let play = self.inner.taken(&device.id).unwrap().play;
                let mut host = self.host.clone();
                host.transport_changed(device.id.clone(), play, Transport::Transitioning);
                host.transport_changed(device.id.clone(), play, Transport::Playing);
            }
            OutputFault::KeepsSilentWhenTakenOver => {}
            _ => self.inner.take_over(&device.id).unwrap(),
        }
        true
    }

    fn regroup_elsewhere(
        &mut self,
        device: &OutputDevice,
        coordinator: Option<&OutputDevice>,
    ) -> bool {
        let hush = self.fault == OutputFault::KeepsSilentAboutGroupsMadeElsewhere;
        self.hushed_if(hush, |output| match coordinator {
            Some(coordinator) => (output.inner).join_elsewhere(&device.id, &coordinator.id),
            None => output.inner.leave_elsewhere(&device.id),
        })
        .unwrap();
        true
    }

    fn hand_over(&mut self, coordinator: &OutputDevice, to: &OutputDevice) -> bool {
        let hush = self.fault == OutputFault::KeepsSilentAboutAHandOver;
        let play = self.inner.current(&coordinator.id).map(|(play, _)| play);
        (self.hushed_if(hush, |output| {
            output.inner.hand_over(&coordinator.id, &to.id)
        }))
        .unwrap();
        // It says that the old coordinator stopped the request that went over to the new one.
        if self.fault == OutputFault::StopsARequestHandedOver
            && let Some(play) = play
        {
            (self.host.clone()).transport_changed(coordinator.id.clone(), play, Transport::Stopped);
        }
        true
    }

    fn remove(&mut self, device: &OutputDevice) -> bool {
        let members: Vec<String> = (self.inner.devices().unwrap().into_iter())
            .filter(|listed| listed.coordinator.as_ref() == Some(&device.id))
            .map(|listed| listed.id)
            .collect();
        self.inner.remove(&device.id).unwrap();
        if self.fault == OutputFault::KeepsAVanishedCoordinator {
            self.vanished = Some((device.id.clone(), members));
        }
        true
    }
}

#[test]
#[should_panic(expected = "'speaker' reports the volume it took when set to 25")]
fn an_output_that_does_not_report_its_volume() {
    output::check(&mut broken_output(OutputFault::KeepsSilentAboutTheVolume));
}

#[test]
#[should_panic(expected = "'speaker' reported on request 0 while request 1 was current")]
fn an_output_that_reports_the_position_of_another_request() {
    output::check(&mut broken_output(OutputFault::PositionsTheWrongRequest));
}

#[test]
#[should_panic(expected = "reported Transitioning for request 0 while request 1 was current")]
fn an_output_that_does_not_name_the_request() {
    output::check(&mut broken_output(OutputFault::ForgetsTheRequestNumber));
}

#[test]
#[should_panic(expected = "'speaker' ends up playing")]
fn an_output_that_never_reports_playing() {
    output::check(&mut broken_output(OutputFault::NeverStarts));
}

#[test]
#[should_panic(expected = "'speaker' refuses a form it does not accept")]
fn an_output_that_takes_a_form_it_did_not_declare() {
    output::check(&mut broken_output(OutputFault::PlaysAnything));
}

#[test]
#[should_panic(expected = "'speaker' reports that the request stopped")]
fn an_output_that_stops_without_saying_so() {
    output::check(&mut broken_output(OutputFault::KeepsSilentAboutStopping));
}

// --- Surfaces ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum SurfaceFault {
    TakesAnyImage,
    HasMoreKeysThanItSays,
    ForgetsTheRelease,
    CannotGoDark,
}

struct BrokenSurface {
    inner: VirtualSurface,
    host: Recorder,
    fault: SurfaceFault,
}

fn broken_surface(fault: SurfaceFault) -> BrokenSurface {
    let host = Recorder::new();
    let keys = KeyGrid {
        rows: 2,
        columns: 3,
        image_width: 72,
        image_height: 72,
    };
    let device = SurfaceDevice {
        id: "deck".into(),
        name: "Deck".into(),
        keys,
    };
    BrokenSurface {
        inner: VirtualSurface::new(vec![device], Box::new(host.clone())),
        host,
        fault,
    }
}

impl Surface for BrokenSurface {
    fn devices(&mut self) -> Result<Vec<SurfaceDevice>, Error> {
        self.inner.devices()
    }

    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        let answer = self.inner.set_key_image(device, row, column, image.clone());
        let in_grid = row < 2 && column < 3;
        match (self.fault, answer) {
            (SurfaceFault::TakesAnyImage, Err(Error::NotSupported)) if in_grid => Ok(()),
            (SurfaceFault::HasMoreKeysThanItSays, Err(Error::NotSupported)) if !in_grid => Ok(()),
            (_, answer) => answer,
        }
    }

    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.inner.clear(device)
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), Error> {
        if self.fault == SurfaceFault::CannotGoDark && percent == 0 {
            return Err(Error::NotSupported);
        }
        self.inner.set_brightness(device, percent)
    }
}

impl surface::Harness for BrokenSurface {
    fn surface(&mut self) -> &mut dyn Surface {
        self
    }

    fn reported(&mut self) -> Vec<Reported> {
        let reported = self.host.take();
        match self.fault {
            SurfaceFault::ForgetsTheRelease => reported
                .into_iter()
                .filter(|report| !matches!(report, Reported::KeyUp { .. }))
                .collect(),
            _ => reported,
        }
    }

    fn press(&mut self, device: &SurfaceDevice, row: u8, column: u8) -> bool {
        self.inner.press(&device.id, row, column).unwrap();
        true
    }
}

#[test]
#[should_panic(expected = "'deck' takes images of its own size only")]
fn a_surface_that_takes_an_image_of_any_size() {
    surface::check(&mut broken_surface(SurfaceFault::TakesAnyImage));
}

#[test]
#[should_panic(expected = "'deck' has no row 2")]
fn a_surface_with_more_keys_than_it_declares() {
    surface::check(&mut broken_surface(SurfaceFault::HasMoreKeysThanItSays));
}

#[test]
#[should_panic(expected = "'deck' reports a press of its last key")]
fn a_surface_that_reports_half_a_press() {
    surface::check(&mut broken_surface(SurfaceFault::ForgetsTheRelease));
}

#[test]
#[should_panic(expected = "'deck' takes every brightness or none")]
fn a_surface_that_takes_some_brightness_and_refuses_another() {
    surface::check(&mut broken_surface(SurfaceFault::CannotGoDark));
}

#[test]
#[should_panic(
    expected = "'speaker' reports that someone else ended request 4, and nothing else of it"
)]
fn an_output_that_takes_what_others_play_for_its_request() {
    output::check(&mut broken_output(OutputFault::TagsWhatOthersPlay));
}

#[test]
#[should_panic(
    expected = "'speaker' reports that someone else ended request 4, and nothing else of it"
)]
fn an_output_that_does_not_say_its_request_was_taken_over() {
    output::check(&mut broken_output(OutputFault::KeepsSilentWhenTakenOver));
}

#[test]
#[should_panic(
    expected = "'speaker' reported what someone else plays while request 1 was Jukelet's"
)]
fn an_output_that_reports_someone_else_while_its_request_plays() {
    output::check(&mut broken_output(OutputFault::ReportsOthersWhileItPlays));
}

#[test]
#[should_panic(expected = "'speaker' leaves what someone else plays alone on a stop")]
fn an_output_that_stops_what_someone_else_plays() {
    output::check(&mut broken_output(OutputFault::StopsOthers));
}

#[test]
#[should_panic(
    expected = "'speaker' plays 'spotify' with an account of its own, but does not list it"
)]
fn an_output_that_owns_an_account_of_a_service_it_does_not_play() {
    output::check(&mut broken_output(
        OutputFault::OwnsAnAccountOfAServiceItDoesNotPlay,
    ));
}

#[test]
#[should_panic(
    expected = "'other' names 'speaker' as its coordinator after joining it, and 'speaker' names none"
)]
fn an_output_that_does_not_say_which_groups_its_devices_are_in() {
    output::check_grouping(&mut broken_output(OutputFault::HidesItsGroups));
}

#[test]
#[should_panic(expected = "'other' reports devices-changed when it joins 'speaker'")]
fn an_output_that_does_not_say_that_its_groups_changed() {
    output::check_grouping(&mut broken_output(OutputFault::KeepsSilentAboutGroups));
}

#[test]
#[should_panic(expected = "'other' is a member of a group and reported TransportChanged")]
fn an_output_whose_member_reports_what_its_group_plays() {
    output::check_grouping(&mut broken_output(OutputFault::SpeaksForTheMember));
}

#[test]
#[should_panic(expected = "'speaker' splits its group up when it leaves it")]
fn an_output_whose_coordinator_leaves_its_members_grouped() {
    output::check_grouping(&mut broken_output(OutputFault::LeavesItsMembersBehind));
}

/// The grouping suite does not pass an output that has no two devices to group, as it could check nothing of it.
#[test]
#[should_panic(
    expected = "the grouping suite needs two devices that declare grouping and are in no group, and has 0"
)]
fn the_grouping_suite_needs_devices_that_group() {
    output::check_grouping(&mut broken_output(OutputFault::NeverStarts));
}

#[test]
#[should_panic(
    expected = "'other' names 'speaker' as its coordinator after joining it outside the host"
)]
fn an_output_that_hides_a_group_made_outside_the_host() {
    output::check(&mut broken_output(OutputFault::HidesItsGroups));
}

#[test]
#[should_panic(expected = "'speaker' reports devices-changed when its group splits up")]
fn an_output_that_does_not_say_that_a_group_split_up() {
    output::check_grouping(&mut broken_output(OutputFault::KeepsSilentAboutASplit));
}

#[test]
#[should_panic(expected = "'other' reports devices-changed when it leaves its group")]
fn an_output_that_does_not_say_that_a_member_left() {
    output::check_grouping(&mut broken_output(
        OutputFault::KeepsSilentAboutAMemberLeaving,
    ));
}

#[test]
#[should_panic(
    expected = "'third' reports devices-changed when it joins 'other', a member of 'speaker'"
)]
fn an_output_that_does_not_say_that_a_device_joined_a_member() {
    output::check_grouping(&mut broken_output(
        OutputFault::KeepsSilentAboutAJoinToAMember,
    ));
}

#[test]
#[should_panic(
    expected = "'other' reports devices-changed when it joins 'speaker' with its member 'third'"
)]
fn an_output_that_does_not_say_that_a_coordinator_brought_its_members() {
    output::check_grouping(&mut broken_output(
        OutputFault::KeepsSilentAboutMembersBroughtAlong,
    ));
}

#[test]
#[should_panic(
    expected = "'other' reports devices-changed when it joins 'speaker' outside the host"
)]
fn an_output_that_does_not_say_that_groups_changed_outside_the_host() {
    output::check_grouping(&mut broken_output(
        OutputFault::KeepsSilentAboutGroupsMadeElsewhere,
    ));
}

#[test]
#[should_panic(
    expected = "'other' reports devices-changed when it takes the group of 'speaker' over"
)]
fn an_output_that_does_not_say_that_a_member_took_its_group_over() {
    output::check_grouping(&mut broken_output(OutputFault::KeepsSilentAboutAHandOver));
}

#[test]
#[should_panic(
    expected = "'speaker' says nothing more of request 12 once 'other' took its group over"
)]
fn an_output_that_stops_a_request_that_went_over_to_another_coordinator() {
    output::check_grouping(&mut broken_output(OutputFault::StopsARequestHandedOver));
}

#[test]
#[should_panic(
    expected = "'other' names 'speaker' as its coordinator, which is not a device of the output"
)]
fn an_output_whose_member_names_a_coordinator_that_went_away() {
    output::check_grouping(&mut broken_output(OutputFault::KeepsAVanishedCoordinator));
}

#[test]
#[should_panic(expected = "'other' reports the volume it took in a group")]
fn an_output_that_sets_a_member_s_volume_for_its_group() {
    output::check(&mut broken_output(OutputFault::SetsTheGroupsVolume));
}

#[test]
#[should_panic(expected = "'speaker' reports that what someone else plays paused")]
fn an_output_that_does_not_say_that_what_someone_else_plays_paused() {
    output::check(&mut broken_output(
        OutputFault::KeepsSilentAboutPausingOthers,
    ));
}

#[test]
#[should_panic(
    expected = "`children` of 'album' for 'stranger0', which is not signed in, needs a sign-in"
)]
fn a_source_that_lists_a_container_whatever_account_a_call_names() {
    source::check_account_of_a_call(&mut broken_source(SourceFault::ListsForAnyAccount));
}

// --- Integrations ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum IntegrationFault {
    AsksWhatTheApiDoesNotHave,
    AsksACommandAsAQuery,
    AsksAQueryWithAList,
    FailsAtAnEventItDoesNotKnow,
    FailsAtAnAnswerItDidNotAsk,
    AsksWithoutEnd,
    KeepsWhatItsServiceAsks,
}

/// The simulated integration with a fault.
struct BrokenIntegration {
    inner: jukelet_plugin_simulators::SimulatedIntegration,
    host: jukelet_sdk::integration::Asking,
    fault: IntegrationFault,
    /// Whether it has asked anything yet.
    started: bool,
}

fn broken_integration(fault: IntegrationFault) -> BrokenIntegration {
    let host = jukelet_sdk::integration::Asking::new();
    BrokenIntegration {
        inner: jukelet_plugin_simulators::SimulatedIntegration::new(Box::new(host.clone())),
        host,
        fault,
        started: false,
    }
}

impl jukelet_plugin_api::integration::Integration for BrokenIntegration {
    fn changed(&mut self, event: String) {
        // It reads every event as one it knows.
        if self.fault == IntegrationFault::FailsAtAnEventItDoesNotKnow {
            assert!(
                !event.contains("something-new"),
                "an event it does not know"
            );
        }
        self.inner.changed(event);
    }

    fn answered(&mut self, request: u64, answer: Result<String, String>) {
        // It takes every answer for one of its own, which it finds by its number among the few it asks.
        if self.fault == IntegrationFault::FailsAtAnAnswerItDidNotAsk {
            (request.checked_sub(1))
                .filter(|slot| *slot < 64)
                .expect("an answer it did not ask");
        }
        // It asks again whenever it is answered.
        if self.fault == IntegrationFault::AsksWithoutEnd {
            self.inner.send(Kind::Query, "node.overview", "{}");
        }
        self.inner.answered(request, answer);
    }

    fn poll(&mut self) {
        if !self.started {
            self.started = true;
            let wrong = match self.fault {
                IntegrationFault::AsksWhatTheApiDoesNotHave => {
                    Some((Kind::Command, "playback.volume", "{}"))
                }
                IntegrationFault::AsksACommandAsAQuery => {
                    Some((Kind::Query, "playback.stop", "{}"))
                }
                IntegrationFault::AsksAQueryWithAList => Some((Kind::Query, "node.overview", "[]")),
                _ => None,
            };
            if let Some((kind, name, input)) = wrong {
                self.inner.send(kind, name, input);
            }
        }
        self.inner.poll();
    }
}

impl jukelet_sdk::integration::Harness for BrokenIntegration {
    fn integration(&mut self) -> &mut dyn jukelet_plugin_api::integration::Integration {
        self
    }

    fn asked(&mut self) -> Vec<jukelet_sdk::integration::Asked> {
        self.host.take()
    }

    fn settle(&mut self) {
        jukelet_plugin_api::integration::Integration::poll(self);
    }

    fn provoke(&mut self) -> bool {
        // Its service asks, and it passes nothing on.
        if self.fault != IntegrationFault::KeepsWhatItsServiceAsks {
            (self.inner).send(Kind::Query, "node.overview", "{}");
        }
        true
    }
}

#[test]
#[should_panic(
    expected = "request 1 asks the command 'playback.volume', which the API does not have"
)]
fn an_integration_that_asks_what_the_api_does_not_have() {
    jukelet_sdk::integration::check(&mut broken_integration(
        IntegrationFault::AsksWhatTheApiDoesNotHave,
    ));
}

#[test]
#[should_panic(expected = "request 1 asks the query 'playback.stop', which the API does not have")]
fn an_integration_that_asks_a_command_as_a_query() {
    jukelet_sdk::integration::check(&mut broken_integration(
        IntegrationFault::AsksACommandAsAQuery,
    ));
}

#[test]
#[should_panic(
    expected = "request 1 ('node.overview') gives a query's fields as something other than a JSON object"
)]
fn an_integration_that_asks_a_query_with_a_list() {
    jukelet_sdk::integration::check(&mut broken_integration(
        IntegrationFault::AsksAQueryWithAList,
    ));
}

#[test]
#[should_panic(expected = "an event it does not know")]
fn an_integration_that_fails_at_an_event_it_does_not_know() {
    jukelet_sdk::integration::check(&mut broken_integration(
        IntegrationFault::FailsAtAnEventItDoesNotKnow,
    ));
}

#[test]
#[should_panic(expected = "an answer it did not ask")]
fn an_integration_that_fails_at_an_answer_it_did_not_ask() {
    jukelet_sdk::integration::check(&mut broken_integration(
        IntegrationFault::FailsAtAnAnswerItDidNotAsk,
    ));
}

#[test]
#[should_panic(expected = "the integration asks again whenever it is answered, 8 rounds on")]
fn an_integration_that_asks_without_end() {
    jukelet_sdk::integration::check(&mut broken_integration(IntegrationFault::AsksWithoutEnd));
}

#[test]
#[should_panic(expected = "the integration asks the node for what its service asked")]
fn an_integration_that_keeps_what_its_service_asks() {
    jukelet_sdk::integration::check(&mut broken_integration(
        IntegrationFault::KeepsWhatItsServiceAsks,
    ));
}
