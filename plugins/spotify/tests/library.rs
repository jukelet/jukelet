//! The library and the items of the source against a stand-in for the Web API on this machine.
//!
//! The answers here are written by hand from the service's reference pages (read on 2026-12-05), with the fields
//! those pages name and made-up identifiers, names and addresses. They are not recorded from the service, and no
//! test reaches it.

mod common;

use common::{ACCOUNT, Host, Route, Shared, exchange, until};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::source::{AccountState, AuthError, BringBack};
use jukelet_plugin_api::types::{
    Artwork, ContentPolicy, Error, Item, ItemKind, ItemNumber, ItemPage, Page, PlayableForm,
    ServiceUri,
};
use jukelet_plugin_spotify::accounts::{Accounts, Random};
use jukelet_plugin_spotify::client::Client;
use jukelet_plugin_spotify::library::REMEMBERED;
use jukelet_plugin_spotify::limits::{Budget, Limits, WINDOW};
use jukelet_plugin_spotify::pkce;
use jukelet_plugin_spotify::sign_in::begin;
use jukelet_plugin_spotify::sign_in::{App, Hosts, REDIRECT};
use jukelet_plugin_spotify::tokens::{Kept, TokenStore};
use jukelet_plugin_spotify::tree_of;
use jukelet_plugin_spotify::{DESCRIBED, Spotify};
use serde_json::{Value, json as object};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A state for each sign-in a test begins, as the host makes a new one each time.
fn fresh() -> String {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    format!("made-up-state-{made}")
}

/// The ceilings the counts of these tests are written for. The plugin's own are larger, and the count works the same
/// under any.
const TESTED: Budget = Budget {
    all: 30,
    exploration: 20,
};

/// The time the tests start at.
const START: u64 = 1_800_000_000;

fn pictures(name: &str) -> Value {
    object!([
        {"url": format!("https://images.example/{name}-640.jpg"), "height": 640, "width": 640},
        {"url": format!("https://images.example/{name}-300.jpg"), "height": 300, "width": 300},
    ])
}

fn artist(number: u32) -> Value {
    object!({
        "external_urls": {"spotify": "https://open.example/artist"},
        "href": "https://api.example/artist",
        "id": format!("madeUpArtist{number}"),
        "images": pictures(&format!("artist{number}")),
        "name": format!("Made-up Artist {number}"),
        "type": "artist",
        "uri": format!("spotify:artist:madeUpArtist{number}"),
    })
}

/// An album as lists give it, without its tracks.
fn album(number: u32) -> Value {
    object!({
        "album_type": "album",
        "total_tracks": 4,
        "external_urls": {"spotify": "https://open.example/album"},
        "href": "https://api.example/album",
        "id": format!("madeUpAlbum{number}"),
        "images": pictures(&format!("album{number}")),
        "name": format!("Made-up Album {number}"),
        "release_date": "2019-05-17",
        "release_date_precision": "day",
        "type": "album",
        "uri": format!("spotify:album:madeUpAlbum{number}"),
        "artists": [
            {"id": "madeUpArtist1", "name": "Made-up Artist 1", "type": "artist"},
            {"id": "madeUpArtist2", "name": "Made-up Artist 2", "type": "artist"},
        ],
    })
}

/// A track as the list of an album's tracks gives it: without its album.
fn track(number: u32) -> Value {
    object!({
        "artists": [{"id": "madeUpArtist1", "name": "Made-up Artist 1", "type": "artist"}],
        "disc_number": 1,
        "duration_ms": 180_000 + number,
        "explicit": false,
        "href": "https://api.example/track",
        "id": format!("madeUpTrack{number}"),
        "name": format!("Made-up Track {number}"),
        "track_number": number % 10,
        "type": "track",
        "uri": format!("spotify:track:madeUpTrack{number}"),
        "is_local": false,
    })
}

/// A track as the service describes one whole: with its album.
fn whole(track: Value, album: Value) -> Value {
    let mut track = track;
    track["album"] = album;
    track
}

fn with(mut value: Value, name: &str, field: Value) -> Value {
    value[name] = field;
    value
}

fn show() -> Value {
    object!({
        "description": "Made up.",
        "explicit": false,
        "id": "madeUpShow1",
        "images": pictures("show1"),
        "media_type": "audio",
        "name": "Made-up Show",
        "type": "show",
        "uri": "spotify:show:madeUpShow1",
        "total_episodes": 3,
    })
}

/// An episode as the list of a show's episodes gives it: without its show.
fn episode(number: u32) -> Value {
    object!({
        "description": "Made up.",
        "duration_ms": 1_200_000 + number,
        "explicit": false,
        "id": format!("madeUpEpisode{number}"),
        "images": pictures(&format!("episode{number}")),
        "is_externally_hosted": false,
        "is_playable": true,
        "languages": ["pl"],
        "name": format!("Made-up Episode {number}"),
        "release_date": format!("2026-11-0{number}"),
        "release_date_precision": "day",
        "resume_point": {"fully_played": false, "resume_position_ms": 0},
        "type": "episode",
        "uri": format!("spotify:episode:madeUpEpisode{number}"),
    })
}

fn book() -> Value {
    object!({
        "authors": [{"name": "Made-up Author"}],
        "narrators": [{"name": "Made-up Narrator"}],
        "id": "madeUpBook1",
        "images": pictures("book1"),
        "name": "Made-up Book",
        "total_chapters": 2,
        "type": "audiobook",
        "uri": "spotify:audiobook:madeUpBook1",
    })
}

fn chapter(number: u32) -> Value {
    object!({
        "chapter_number": number,
        "duration_ms": 900_000 + number,
        "explicit": false,
        "id": format!("madeUpChapter{number}"),
        "images": [],
        "is_playable": true,
        "name": format!("Made-up Chapter {number}"),
        "release_date": "2021",
        "release_date_precision": "year",
        "type": "episode",
        "uri": format!("spotify:episode:madeUpChapter{number}"),
    })
}

fn playlist(number: u32, owner: &str, collaborative: bool) -> Value {
    object!({
        "collaborative": collaborative,
        "description": null,
        "id": format!("madeUpList{number}"),
        "images": pictures(&format!("list{number}")),
        "name": format!("Made-up List {number}"),
        "owner": {"id": owner, "type": "user", "display_name": format!("Owner {owner}")},
        "public": false,
        "snapshot_id": "madeUpSnapshot",
        "items": {"href": "https://api.example/items", "total": 5},
        "type": "playlist",
        "uri": format!("spotify:playlist:madeUpList{number}"),
    })
}

fn paged(items: Vec<Value>) -> Route {
    Route::Paged { items, most: 50 }
}

fn refusal(status: u16) -> Route {
    Route::Refused(
        status,
        object!({"error": {"status": status, "message": "made up: refused"}}),
    )
}

/// The stand-in with a small library of one account.
fn service() -> Host {
    let api = Host::start();
    let saved =
        |name: &str, value: Value| object!({"added_at": "2026-11-01T10:00:00Z", name: value});
    api.at(
        "/v1/me",
        Route::One(object!({
            "id": "madeupuser", "account_id": "madeUpAccount1", "display_name": "Made Up",
        })),
    );

    // Albums: two saved, and one that was taken down and has no name. A third is listed under an artist only.
    api.at(
        "/v1/me/albums",
        paged(vec![
            saved("album", album(1)),
            saved("album", with(album(9), "name", "".into())),
            saved("album", album(2)),
        ]),
    );
    for number in [1, 2, 3] {
        api.at(
            &format!("/v1/albums/madeUpAlbum{number}"),
            Route::One(album(number)),
        );
    }
    api.at(
        "/v1/albums/madeUpAlbum1/tracks",
        paged(vec![
            track(11),
            // One the account may not play, and one that is restricted.
            with(track(12), "is_playable", false.into()),
            with(track(13), "restrictions", object!({"reason": "market"})),
            // One of other artists, as a recital of several composers has: the same artist twice is named once.
            with(
                with(track(14), "disc_number", 2.into()),
                "artists",
                object!([
                    {"id": "madeUpArtist3", "name": "Made-up Artist 3", "type": "artist"},
                    {"id": "madeUpArtist2", "name": "Made-up Artist 2", "type": "artist"},
                    {"id": "madeUpArtist3", "name": "Made-up Artist 3", "type": "artist"},
                ]),
            ),
        ]),
    );
    api.at("/v1/albums/madeUpAlbum2/tracks", paged(vec![track(21)]));
    api.at("/v1/albums/madeUpAlbum3/tracks", paged(vec![track(31)]));
    for (number, of) in [(11, 1), (21, 2)] {
        api.at(
            &format!("/v1/tracks/madeUpTrack{number}"),
            Route::One(whole(track(number), album(of))),
        );
    }

    // Artists: three followed; the service gives an artist's albums ten at a time.
    api.at(
        "/v1/me/following",
        Route::Followed(vec![artist(1), artist(2), artist(3)]),
    );
    api.at("/v1/artists/madeUpArtist1", Route::One(artist(1)));
    api.at(
        "/v1/artists/madeUpArtist1/albums",
        Route::Paged {
            items: vec![album(1), album(3)],
            most: 10,
        },
    );
    for number in [2, 3] {
        api.at(
            &format!("/v1/artists/madeUpArtist{number}/albums"),
            Route::Paged {
                items: Vec::new(),
                most: 10,
            },
        );
    }

    // Playlists: the account's own, one of someone else that it follows, and one it collaborates on.
    api.at(
        "/v1/me/playlists",
        paged(vec![
            playlist(1, "madeupuser", false),
            playlist(2, "someoneelse", false),
            playlist(3, "someoneelse", true),
        ]),
    );
    api.at(
        "/v1/playlists/madeUpList1",
        Route::One(playlist(1, "madeupuser", false)),
    );
    let entry = |item: Value| object!({"added_at": "2026-11-01T10:00:00Z", "added_by": {"id": "madeupuser"}, "is_local": false, "item": item});
    api.at(
        "/v1/playlists/madeUpList1/items",
        paged(vec![
            entry(whole(track(11), album(1))),
            // An entry whose item is gone, a file of the listener's own, and the first track once more.
            entry(Value::Null),
            object!({"is_local": true, "item": {
                "id": null, "name": "A file", "type": "track", "uri": "spotify:local:a:b:c:1", "is_local": true,
            }}),
            entry(whole(track(11), album(1))),
            entry(with(episode(1), "show", show())),
            // An entry under the older name of the field.
            object!({"is_local": false, "track": whole(track(21), album(2))}),
        ]),
    );
    // The stand-in gives the entries of every playlist; a test of a refusal says so itself.
    api.at(
        "/v1/playlists/madeUpList2/items",
        paged(vec![entry(whole(track(21), album(2)))]),
    );
    api.at(
        "/v1/playlists/madeUpList3/items",
        paged(vec![entry(whole(track(21), album(2)))]),
    );

    // A show with three episodes: one that cannot be played, and one without a picture of its own.
    api.at("/v1/me/shows", paged(vec![saved("show", show())]));
    api.at("/v1/shows/madeUpShow1", Route::One(show()));
    api.at(
        "/v1/shows/madeUpShow1/episodes",
        paged(vec![
            episode(1),
            with(episode(2), "is_playable", false.into()),
            with(episode(3), "images", object!([])),
        ]),
    );
    api.at(
        "/v1/episodes/madeUpEpisode1",
        Route::One(with(episode(1), "show", show())),
    );

    // An audiobook with two chapters, which the service calls episodes.
    api.at("/v1/me/audiobooks", paged(vec![book()]));
    api.at("/v1/audiobooks/madeUpBook1", Route::One(book()));
    api.at(
        "/v1/audiobooks/madeUpBook1/chapters",
        paged(vec![chapter(1), chapter(2)]),
    );
    api.at(
        "/v1/chapters/madeUpChapter1",
        Route::One(with(chapter(1), "audiobook", book())),
    );

    // The catalogue a search finds in: what the library has, as the service describes it in a search.
    api.at(
        "/v1/search",
        Route::Search(vec![
            artist(1),
            album(1),
            album(2),
            album(3),
            playlist(1, "madeupuser", false),
            whole(track(11), album(1)),
            whole(track(21), album(2)),
            show(),
            book(),
        ]),
    );
    api.at("/v1/me/library", Route::Changed);

    // Liked songs.
    api.at(
        "/v1/me/tracks",
        paged(vec![
            saved("track", whole(track(11), album(1))),
            saved("track", whole(track(21), album(2))),
        ]),
    );
    api
}

/// A stand-in, a clock the test moves, and the client of a signed-in account over them.
struct World {
    api: Host,
    now: Arc<AtomicU64>,
    limits: Limits,
    store: Shared,
    /// Makes the clock panic, as a part the host handed over might.
    clock_fails: Arc<AtomicBool>,
}

impl World {
    fn over(api: Host, budget: Budget) -> Self {
        let world = World {
            api,
            now: Arc::new(AtomicU64::new(START)),
            limits: Limits::with(budget),
            store: Shared::default(),
            clock_fails: Arc::default(),
        };
        let kept = Kept {
            access: "made-up-access".into(),
            access_until: START + 100 * REMEMBERED,
            refresh: "made-up-refresh".into(),
            signed_in: START,
            scope: "user-library-read".into(),
            day_unsure: false,
            app: None,
        };
        (world.store.clone())
            .save(ACCOUNT, &kept.to_text())
            .unwrap();
        world
    }

    /// With room for every request the suites make.
    fn new() -> Self {
        Self::over(
            service(),
            Budget {
                all: 100_000,
                exploration: 100_000,
            },
        )
    }

    fn client(&self) -> Client {
        self.client_of(ACCOUNT)
    }

    fn client_of(&self, account: &str) -> Client {
        // No test here but those of a sign-in needs the token endpoint: the access token holds throughout.
        self.client_at(account, &self.api.url)
    }

    /// The client of an account whose listener signs in at `accounts`.
    fn client_at(&self, account: &str, accounts: &str) -> Client {
        let now = self.now.clone();
        let fails = self.clock_fails.clone();
        Client::new(
            App {
                client_id: "0123456789abcdef0123456789abcdef".into(),
                redirect: REDIRECT.into(),
            },
            Hosts {
                accounts: accounts.to_owned(),
                api: self.api.url.clone(),
            },
            account,
            exchange(),
            Arc::new(move || {
                assert!(!fails.load(Ordering::SeqCst), "the made-up clock fails");
                now.load(Ordering::SeqCst)
            }),
            Box::new(self.store.clone()),
            self.limits.clone(),
        )
    }

    /// The client of an account whose library is at another stand-in of the Web API.
    fn client_over(&self, account: &str, api: &Host) -> Client {
        let over = World {
            api: api.clone(),
            now: self.now.clone(),
            limits: self.limits.clone(),
            store: self.store.clone(),
            clock_fails: self.clock_fails.clone(),
        };
        over.client_of(account)
    }

    fn source(&self) -> Spotify {
        Spotify::answering_at_once(self.client()).with_audiobooks(true)
    }

    fn later(&self, seconds: u64) {
        self.now.fetch_add(seconds, Ordering::SeqCst);
    }
}

fn first(limit: u32) -> Page {
    Page {
        cursor: None,
        limit,
    }
}

fn listed(source: &mut Spotify, id: &str) -> Vec<Item> {
    let page = source.children(id.into(), first(50), None).unwrap();
    assert_eq!(page.next, None, "{id}");
    page.items
}

fn titles(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.title.as_str()).collect()
}

fn cover(name: &str) -> Option<Artwork> {
    Some(Artwork::Url(format!(
        "https://images.example/{name}-640.jpg"
    )))
}

/// What the service's terms ask of every item of the service.
const ASKED: ContentPolicy = ContentPolicy {
    no_overlap: true,
    no_alarm: true,
    metadata_required: true,
    artwork_as_given: true,
};

/// For how long the host may keep an item of the service: a day (D90).
const A_DAY: Option<u32> = Some(24 * 60 * 60);

#[test]
fn the_source_passes_the_source_suite_and_the_tree_suite() {
    let world = World::new();
    let mut source = world.source();
    jukelet_sdk::source::check(&mut source, "spotify:track:made-up");
    jukelet_sdk::tree::check(&mut source, "library/else");
    // A well-formed identifier the service does not have is one the source does not have either.
    for id in ["spotify:track:madeUpNowhere", "spotify:album:madeUpNowhere"] {
        assert_eq!(source.get(id.into(), None), Err(Error::NotFound), "{id}");
        assert_eq!(
            source.children(id.into(), first(10), None),
            Err(Error::NotFound),
            "{id}"
        );
        assert_eq!(source.forms(id.into(), None), Err(Error::NotFound), "{id}");
    }
    // Every request carried the account's token, and none went anywhere but to the Web API under /v1.
    for seen in world.api.seen() {
        assert!(seen.line.starts_with("GET /v1/"), "{}", seen.line);
        assert_eq!(seen.header("authorization"), Some("Bearer made-up-access"));
    }
}

#[test]
fn the_roots_are_the_shelves_of_the_library() {
    let world = World::new();
    let mut source = world.source();
    let roots = Source::roots(&mut source, None).unwrap();
    assert_eq!(
        titles(&roots),
        [
            "Albums",
            "Artists",
            "Playlists",
            "Podcasts",
            "Audiobooks",
            "Liked songs"
        ]
    );
    assert!(roots.iter().all(|shelf| {
        shelf.kind == Some(ItemKind::Folder) && shelf.has_children && !shelf.playable
    }));
    // The shelves are the plugin's own, and asking for them asks the service nothing.
    assert!(world.api.seen().is_empty());

    // Audiobooks are shown only where the household says its account has them.
    let mut source = Spotify::answering_at_once(world.client());
    let roots = Source::roots(&mut source, None).unwrap();
    assert_eq!(roots.len(), 5);
    assert!(!titles(&roots).contains(&"Audiobooks"));
    assert_eq!(
        source.get("library/audiobooks".into(), None),
        Err(Error::NotFound)
    );
    assert_eq!(
        source.children("library/audiobooks".into(), first(10), None),
        Err(Error::NotFound)
    );
    let tree = source.tree().expect("the library is a tree");
    assert_eq!(tree.roots(None).unwrap().len(), 5);
    assert_eq!(
        tree.entries("library/audiobooks".into(), first(10), None),
        Err(Error::NotFound)
    );
}

#[test]
fn an_album_and_its_tracks_are_described_with_what_plays_and_what_does_not() {
    let world = World::new();
    let mut source = world.source();
    let albums = listed(&mut source, "library/albums");
    // The album without a name is left out.
    assert_eq!(titles(&albums), ["Made-up Album 1", "Made-up Album 2"]);
    assert_eq!(
        albums[0],
        Item {
            external: "spotify:album:madeUpAlbum1".into(),
            title: "Made-up Album 1".into(),
            subtitle: Some("Made-up Artist 1, Made-up Artist 2".into()),
            duration_ms: None,
            artwork: cover("album1"),
            playable: false,
            has_children: true,
            kind: Some(ItemKind::Album),
            number: None,
            released: Some(1_558_051_200),
            policy: ASKED,
            cache_for: A_DAY,
            // An album is kept under its first artist.
            ancestors: vec!["spotify:artist:madeUpArtist1".into()],
        }
    );

    let tracks = listed(&mut source, "spotify:album:madeUpAlbum1");
    assert_eq!(
        tracks[0],
        Item {
            external: "spotify:track:madeUpTrack11".into(),
            title: "Made-up Track 11".into(),
            subtitle: Some("Made-up Artist 1".into()),
            duration_ms: Some(180_011),
            // A track has its album's picture and is inside its album and its own artists.
            artwork: cover("album1"),
            playable: true,
            has_children: false,
            kind: Some(ItemKind::Track),
            number: Some(ItemNumber {
                disc: Some(1),
                track: 1
            }),
            released: None,
            policy: ASKED,
            cache_for: A_DAY,
            ancestors: vec![
                "spotify:album:madeUpAlbum1".into(),
                "spotify:artist:madeUpArtist1".into(),
            ],
        }
    );
    assert_eq!(
        tracks
            .iter()
            .map(|track| track.playable)
            .collect::<Vec<_>>(),
        [true, true, true, true],
        "also what the service marks as not playable for the account that asks, or as restricted"
    );
    assert_eq!(
        tracks[3].number,
        Some(ItemNumber {
            disc: Some(2),
            track: 4
        })
    );
    // A track of other artists than the album's is inside those artists, not the album's.
    assert_eq!(
        tracks[3].ancestors,
        [
            "spotify:album:madeUpAlbum1",
            "spotify:artist:madeUpArtist3",
            "spotify:artist:madeUpArtist2",
        ]
    );
    // A track is played by the service's URI, whatever the service says the account that asks may play; what is
    // not a track or an episode has no form.
    assert_eq!(
        source.forms("spotify:track:madeUpTrack11".into(), None),
        Ok(vec![PlayableForm::ServiceUri(ServiceUri {
            service: "spotify".into(),
            uri: "spotify:track:madeUpTrack11".into(),
        })])
    );
    assert_eq!(
        source
            .forms("spotify:track:madeUpTrack12".into(), None)
            .map(|forms| forms.len()),
        Ok(1)
    );
    assert_eq!(
        source.forms("spotify:album:madeUpAlbum1".into(), None),
        Ok(vec![])
    );

    // A track is described the same when it is asked for by itself, from another shape of the service's answer.
    let mut alone = world.source();
    assert_eq!(
        alone
            .get("spotify:track:madeUpTrack11".into(), None)
            .as_ref(),
        Ok(&tracks[0])
    );
    let mut liked = world.source();
    assert_eq!(listed(&mut liked, "library/tracks")[0], tracks[0]);
}

#[test]
fn every_playlist_can_be_opened_and_a_refusal_of_its_entries_is_the_answer_of_the_listing() {
    let world = World::new();
    let mut source = world.source();
    let playlists = listed(&mut source, "library/playlists");
    assert_eq!(
        playlists[0],
        Item {
            external: "spotify:playlist:madeUpList1".into(),
            title: "Made-up List 1".into(),
            subtitle: Some("Owner madeupuser".into()),
            duration_ms: None,
            artwork: cover("list1"),
            playable: false,
            has_children: true,
            kind: Some(ItemKind::Playlist),
            number: None,
            released: None,
            policy: ASKED,
            cache_for: A_DAY,
            ancestors: Vec::new(),
        }
    );
    // Every playlist can be opened, also someone else's that the account only follows: what a playlist is does
    // not depend on who asks (D183, D194), so who the account is is not asked.
    assert_eq!(
        (playlists.iter().map(|list| list.has_children)).collect::<Vec<_>>(),
        [true, true, true]
    );
    let asked = world.api.asked();
    assert_eq!(asked.iter().filter(|path| *path == "/v1/me").count(), 0);

    // The entries: tracks and episodes, each once, without what has no identifier or is gone.
    let entries = listed(&mut source, "spotify:playlist:madeUpList1");
    assert_eq!(
        titles(&entries),
        ["Made-up Track 11", "Made-up Episode 1", "Made-up Track 21"]
    );
    assert_eq!(entries[1].kind, Some(ItemKind::Episode));
    assert!(
        (world.api.asked().last().unwrap())
            .starts_with("/v1/playlists/madeUpList1/items?additional_types=track,episode&limit=50")
    );
    // The cursor counts the service's entries, so that the page after a short one starts where it must.
    let page = source
        .children("spotify:playlist:madeUpList1".into(), first(4), None)
        .unwrap();
    assert_eq!(titles(&page.items), ["Made-up Track 11"]);
    assert_eq!(page.next.as_deref(), Some("4"));

    // Read page after page, a track the playlist holds twice is given once, where it is first.
    let later = |cursor: &str| Page {
        cursor: Some(cursor.into()),
        limit: 50,
    };
    let id = || "spotify:playlist:madeUpList1".to_owned();
    assert_eq!(
        titles(&source.children(id(), first(1), None).unwrap().items),
        ["Made-up Track 11"]
    );
    let page = source.children(id(), later("1"), None).unwrap();
    assert_eq!(
        titles(&page.items),
        ["Made-up Episode 1", "Made-up Track 21"]
    );
    assert_eq!(page.next, None);

    // A later page asked for when the pages before it are forgotten is the same page: the entries before it are
    // read again, so the track that is there a second time is not listed a second time.
    world.later(REMEMBERED);
    let asked = world.api.asked().len();
    let page = source.children(id(), later("3"), None).unwrap();
    assert_eq!(
        titles(&page.items),
        ["Made-up Episode 1", "Made-up Track 21"]
    );
    assert_eq!(
        world.api.asked()[asked..],
        [
            "/v1/playlists/madeUpList1/items?additional_types=track,episode&limit=3&offset=0",
            "/v1/playlists/madeUpList1/items?additional_types=track,episode&limit=50&offset=3"
        ]
    );

    // The service gives the entries only to an account that owns the playlist or collaborates on it: its refusal
    // is the answer when the playlist is opened, with its words and the likely cause, and is not kept for the next
    // asking.
    world
        .api
        .at("/v1/playlists/madeUpList2/items", refusal(403));
    let refused = Err(Error::Other(
        "the service refuses the account the entries of the playlist, likely because it neither owns the \
         playlist nor collaborates on it: made up: refused"
            .into(),
    ));
    let list = || "spotify:playlist:madeUpList2".to_owned();
    assert_eq!(source.children(list(), first(50), None), refused);
    assert_eq!(source.children(list(), later("3"), None), refused);
    // The same playlist asked for by itself is described as the list described it.
    let mut alone = world.source();
    assert_eq!(
        alone
            .get("spotify:playlist:madeUpList1".into(), None)
            .as_ref(),
        Ok(&playlists[0])
    );
    assert!(
        (world.api.asked().iter())
            .any(|path| path.starts_with("/v1/playlists/madeUpList1?fields="))
    );
}

#[test]
fn episodes_and_chapters_are_inside_what_they_belong_to() {
    let world = World::new();
    let mut source = world.source();
    let shows = listed(&mut source, "library/shows");
    assert_eq!(shows[0].kind, Some(ItemKind::Podcast));
    assert!(shows[0].has_children && !shows[0].playable);

    let episodes = listed(&mut source, "spotify:show:madeUpShow1");
    assert_eq!(
        episodes[0],
        Item {
            external: "spotify:episode:madeUpEpisode1".into(),
            title: "Made-up Episode 1".into(),
            subtitle: Some("Made-up Show".into()),
            duration_ms: Some(1_200_001),
            artwork: cover("episode1"),
            playable: true,
            has_children: false,
            kind: Some(ItemKind::Episode),
            number: None,
            // 2026-11-01.
            released: Some(1_793_491_200),
            policy: ASKED,
            cache_for: A_DAY,
            ancestors: vec!["spotify:show:madeUpShow1".into()],
        }
    );
    // Also the one the service marks as not playable for the account that asks.
    assert!(episodes[1].playable);
    // An episode without a picture of its own has its show's.
    assert_eq!(episodes[2].artwork, cover("show1"));
    let mut alone = world.source();
    assert_eq!(
        alone
            .get("spotify:episode:madeUpEpisode1".into(), None)
            .as_ref(),
        Ok(&episodes[0])
    );

    // An audiobook is an album of numbered chapters, which the service names as episodes.
    let books = listed(&mut source, "library/audiobooks");
    assert_eq!(books[0].kind, Some(ItemKind::Album));
    assert_eq!(books[0].subtitle.as_deref(), Some("Made-up Author"));
    let chapters = listed(&mut source, "spotify:audiobook:madeUpBook1");
    assert_eq!(
        chapters[0],
        Item {
            external: "spotify:episode:madeUpChapter1".into(),
            title: "Made-up Chapter 1".into(),
            subtitle: Some("Made-up Book".into()),
            duration_ms: Some(900_001),
            artwork: cover("book1"),
            playable: true,
            has_children: false,
            kind: Some(ItemKind::Track),
            number: Some(ItemNumber {
                disc: None,
                track: 1
            }),
            // 2021-01-01.
            released: Some(1_609_459_200),
            policy: ASKED,
            cache_for: A_DAY,
            ancestors: vec!["spotify:audiobook:madeUpBook1".into()],
        }
    );
    // Asked for by itself, a chapter is not among the service's episodes and is asked for as a chapter.
    let mut alone = world.source();
    assert_eq!(
        alone
            .get("spotify:episode:madeUpChapter1".into(), None)
            .as_ref(),
        Ok(&chapters[0])
    );
    let asked = world.api.asked();
    assert_eq!(
        asked[asked.len() - 2..],
        ["/v1/episodes/madeUpChapter1", "/v1/chapters/madeUpChapter1"]
    );
}

#[test]
fn lists_are_asked_in_pages_the_service_takes() {
    let api = service();
    let albums: Vec<Value> = (100..220)
        .map(|number| object!({"added_at": "2026-11-01T10:00:00Z", "album": album(number)}))
        .collect();
    api.at("/v1/me/albums", paged(albums));
    api.at(
        "/v1/artists/madeUpArtist1/albums",
        Route::Paged {
            items: (100..125).map(album).collect(),
            most: 10,
        },
    );
    let world = World::over(
        api,
        Budget {
            all: 1000,
            exploration: 1000,
        },
    );
    let mut source = world.source();

    // More than the service gives at once is asked for as the most it gives, and the cursor is where to go on.
    let mut page = source
        .children("library/albums".into(), first(500), None)
        .unwrap();
    assert_eq!(page.items.len(), 50);
    assert_eq!(page.next.as_deref(), Some("50"));
    assert_eq!(world.api.asked(), ["/v1/me/albums?limit=50&offset=0"]);
    let mut count = page.items.len();
    while let Some(cursor) = page.next {
        page = source
            .children(
                "library/albums".into(),
                Page {
                    cursor: Some(cursor),
                    limit: 500,
                },
                None,
            )
            .unwrap();
        count += page.items.len();
    }
    assert_eq!(count, 120);
    assert_eq!(
        world.api.asked().last().unwrap(),
        "/v1/me/albums?limit=50&offset=100"
    );

    // An artist's albums come ten at a time.
    let page = source
        .children("spotify:artist:madeUpArtist1".into(), first(50), None)
        .unwrap();
    assert_eq!(page.items.len(), 10);
    assert_eq!(page.next.as_deref(), Some("10"));
    assert_eq!(
        world.api.asked().last().unwrap(),
        "/v1/artists/madeUpArtist1/albums?include_groups=album,single,compilation&limit=10&offset=0"
    );

    // The artists the account follows are paged by the last artist of the page before.
    let page = source
        .children("library/artists".into(), first(2), None)
        .unwrap();
    assert_eq!(
        titles(&page.items),
        ["Made-up Artist 1", "Made-up Artist 2"]
    );
    assert_eq!(page.next.as_deref(), Some("madeUpArtist2"));
    let page = source
        .children(
            "library/artists".into(),
            Page {
                cursor: page.next,
                limit: 2,
            },
            None,
        )
        .unwrap();
    assert_eq!(titles(&page.items), ["Made-up Artist 3"]);
    assert_eq!(page.next, None);
    assert_eq!(
        world.api.asked().last().unwrap(),
        "/v1/me/following?type=artist&limit=2&after=madeUpArtist2"
    );

    // A cursor that is none of the source's is no page of it, and is not sent to the service.
    let asked = world.api.asked().len();
    for (id, cursor) in [
        ("library/albums", "ten"),
        ("library/albums", "-1"),
        ("library/artists", "a&type=user"),
    ] {
        let page = Page {
            cursor: Some(cursor.into()),
            limit: 10,
        };
        assert_eq!(source.children(id.into(), page, None), Err(Error::NotFound));
    }
    assert_eq!(world.api.asked().len(), asked);
    // A page of nothing asks nothing.
    assert_eq!(
        source.children("library/albums".into(), first(0), None),
        Ok(ItemPage {
            items: Vec::new(),
            next: None
        })
    );
    assert_eq!(world.api.asked().len(), asked);
}

#[test]
fn what_the_service_said_is_remembered_for_a_while_and_then_asked_again() {
    let world = World::new();
    let mut source = world.source();
    let tracks = listed(&mut source, "spotify:album:madeUpAlbum1");
    // The album itself and its tracks: two requests.
    assert_eq!(
        world.api.asked(),
        [
            "/v1/albums/madeUpAlbum1",
            "/v1/albums/madeUpAlbum1/tracks?limit=50&offset=0"
        ]
    );
    // The tracks that were listed, their forms and the same page again ask nothing.
    for track in &tracks {
        assert_eq!(source.get(track.external.clone(), None).as_ref(), Ok(track));
        source.forms(track.external.clone(), None).unwrap();
    }
    assert_eq!(listed(&mut source, "spotify:album:madeUpAlbum1"), tracks);
    assert_eq!(world.api.asked().len(), 2);

    // Later they are asked for again, so that what is shown is what the service has: a page and the items it
    // listed are remembered for a quarter of an hour.
    world.later(REMEMBERED);
    world.api.at(
        "/v1/albums/madeUpAlbum1/tracks",
        paged(vec![with(
            track(11),
            "name",
            "Made-up Track, renamed".into(),
        )]),
    );
    assert_eq!(
        titles(&listed(&mut source, "spotify:album:madeUpAlbum1")),
        ["Made-up Track, renamed"]
    );
    assert_eq!(world.api.asked().len(), 4);
    assert_eq!(
        source
            .get("spotify:track:madeUpTrack11".into(), None)
            .unwrap()
            .title,
        "Made-up Track, renamed"
    );

    // Told to forget, the source gives nothing that was said before, and asks for the album too.
    source.forget_answers();
    listed(&mut source, "spotify:album:madeUpAlbum1");
    assert_eq!(world.api.asked().len(), 6);
}

#[test]
fn the_service_is_asked_on_a_thread_of_the_sources_own() {
    let world = World::new();
    let mut source = Spotify::new(world.client());
    let mut answers = Vec::new();
    let began = std::time::Instant::now();
    let page = loop {
        match source.children("library/albums".into(), first(50), None) {
            Ok(page) => break page,
            // Not come yet: the host asks again.
            Err(Error::Timeout) => {
                answers.push(Error::Timeout);
                assert!(began.elapsed() < std::time::Duration::from_secs(60));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(error) => panic!("the albums: {error:?}"),
        }
    };
    assert_eq!(titles(&page.items), ["Made-up Album 1", "Made-up Album 2"]);
    assert!(!answers.is_empty(), "the first answer does not wait");
    // However often it was asked meanwhile, the service was asked once.
    assert_eq!(world.api.asked(), ["/v1/me/albums?limit=50&offset=0"]);
}

#[test]
fn a_refusal_of_the_service_is_said_as_the_contract_says_it() {
    // An account that is not signed in.
    let world = World::new();
    world.store.clone().clear(ACCOUNT).unwrap();
    let mut source = world.source();
    assert_eq!(
        source.children("library/albums".into(), first(50), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.get("spotify:album:madeUpAlbum1".into(), None),
        Err(Error::AuthorisationNeeded)
    );
    assert!(world.api.seen().is_empty());
    // The shelves are there all the same, so that a tile has something to say it on.
    assert_eq!(Source::roots(&mut source, None).unwrap().len(), 6);

    // A failure is said once to who asks, and the question is then asked again. A wait the service asks for
    // holds for what is asked next.
    let world = World::new();
    world.api.at("/v1/me/albums", refusal(503));
    let mut source = world.source();
    assert_eq!(
        source.children("library/albums".into(), first(50), None),
        Err(Error::Unreachable("the service answered 503".into()))
    );
    world.api.at("/v1/me/albums", refusal(429));
    assert_eq!(
        source.children("library/albums".into(), first(50), None),
        Err(Error::RateLimited(60))
    );
    let asked = world.api.asked().len();
    assert_eq!(
        source.children("library/shows".into(), first(50), None),
        Err(Error::RateLimited(60))
    );
    assert_eq!(world.api.asked().len(), asked, "nothing is asked in a wait");
    world.later(60);
    world.api.at("/v1/me/albums", refusal(403));
    assert_eq!(
        source.children("library/albums".into(), first(50), None),
        Err(Error::Other(
            "the service refuses the account: made up: refused".into()
        ))
    );
}

#[test]
fn screens_do_not_take_the_requests_of_playback() {
    let world = World::over(
        service(),
        Budget {
            all: 5,
            exploration: 3,
        },
    );
    let mut source = world.source();
    // Three requests for screens are sent: an album, its tracks, and the albums of the library.
    listed(&mut source, "spotify:album:madeUpAlbum1");
    listed(&mut source, "library/albums");
    assert_eq!(world.api.asked().len(), 3);
    // The fourth is not. The plugin's own count is no wait its service asked for: the host is told the answer has
    // not come, not that the service asks to wait, and asks again.
    assert_eq!(
        source.children("library/shows".into(), first(50), None),
        Err(Error::Timeout)
    );
    assert_eq!(world.api.asked().len(), 3);
    // What is remembered is still given.
    assert_eq!(listed(&mut source, "library/albums").len(), 2);
    // When the window has passed the shelf is listed.
    world.later(WINDOW);
    assert_eq!(listed(&mut source, "library/shows").len(), 1);
}

#[test]
fn a_deep_page_of_a_long_playlist_asked_alone_has_no_repeats() {
    let api = service();
    // Every track is in the playlist twice: the second half repeats the first.
    let entries: Vec<Value> = (0..1200)
        .map(|number| object!({"is_local": false, "item": whole(track(1000 + number % 600), album(1))}))
        .chain([object!({"is_local": false, "item": whole(track(5000), album(1))})])
        .collect();
    api.at("/v1/playlists/madeUpList1/items", paged(entries));
    // The plugin's own ceilings: twenty requests of exploration in thirty seconds.
    let world = World::over(api, TESTED);
    let mut source = world.source();
    let mut ask = |cursor: &str| {
        source.children(
            "spotify:playlist:madeUpList1".into(),
            Page {
                cursor: Some(cursor.into()),
                limit: 50,
            },
            None,
        )
    };
    // Nothing of the playlist is remembered. The entries before the page are read, a few requests a try, and
    // the page has not come until they are there; beyond the ceiling the source says how long to wait.
    let (mut tries, mut waits) = (0, 0);
    let page = loop {
        match ask("550") {
            Ok(page) => break page,
            Err(Error::Timeout) => tries += 1,
            Err(Error::RateLimited(seconds)) => {
                waits += 1;
                world.later(u64::from(seconds));
            }
            Err(error) => panic!("the page: {error:?}"),
        }
        assert!(tries + waits < 100);
    };
    assert_eq!(
        world.api.asked().len(),
        12,
        "eleven requests before the page"
    );
    assert_eq!((tries, waits), (2, 0));
    assert_eq!(page.items.len(), 50);
    assert_eq!(page.items[0].title, "Made-up Track 1550");
    assert_eq!(page.next.as_deref(), Some("600"));
    // The pages of the second half hold nothing that was not listed, however they are asked for: a try at one
    // goes through what cannot be shown, and the last one finds the track that is new.
    let last = loop {
        match ask("600") {
            Ok(page) => break page,
            // Not come, or held back by the plugin's own count until the window has room: time passes.
            Err(Error::Timeout) => world.later(1),
            Err(Error::RateLimited(seconds)) => world.later(u64::from(seconds)),
            Err(error) => panic!("the page: {error:?}"),
        }
    };
    assert_eq!(titles(&last.items), ["Made-up Track 5000"]);
    assert_eq!(last.next, None);
}

#[test]
fn a_list_with_much_that_cannot_be_shown_is_not_cut_short() {
    let api = service();
    // Three hundred albums that were taken down, and one that is there after them.
    let mut albums: Vec<Value> = (0..300)
        .map(|number| object!({"album": with(album(500 + number), "name", "".into())}))
        .collect();
    albums.push(object!({"album": album(7)}));
    api.at("/v1/me/albums", paged(albums));
    let entries: Vec<Value> = (0..300)
        .map(|_| object!({"is_local": false, "item": null}))
        .chain([object!({"is_local": false, "item": whole(track(11), album(1))})])
        .collect();
    api.at("/v1/playlists/madeUpList1/items", paged(entries));
    let world = World::over(
        api,
        Budget {
            all: 1000,
            exploration: 1000,
        },
    );
    let mut source = world.source();

    for id in ["library/albums", "spotify:playlist:madeUpList1"] {
        let before = world.api.asked().len();
        // One try asks a few pages and says that the answer has not come; it does not say the list has ended.
        assert_eq!(
            source.children(id.into(), first(50), None),
            Err(Error::Timeout),
            "{id}"
        );
        assert_eq!(world.api.asked().len() - before, 5, "{id}");
        // The next try goes on where the first came to, and finds what is there.
        let page = source.children(id.into(), first(50), None).unwrap();
        assert_eq!(page.items.len(), 1, "{id}");
        assert_eq!(page.next, None);
        assert_eq!(world.api.asked().len() - before, 7, "{id}");
        assert!(
            (world.api.asked().last().unwrap()).ends_with("limit=50&offset=300"),
            "{id}"
        );
    }
}

#[test]
fn what_was_learnt_of_one_account_is_not_said_of_the_next() {
    let world = World::new();
    let mut source = world.source();
    let own = |source: &mut Spotify| {
        (listed(source, "library/playlists").iter())
            .map(|list| list.has_children)
            .collect::<Vec<_>>()
    };
    assert_eq!(own(&mut source), [true, true, true]);
    listed(&mut source, "spotify:album:madeUpAlbum1");

    // Signed out, the source gives nothing of what it knew.
    source.with_client(|client| client.forget()).unwrap();
    assert_eq!(
        source.children("library/playlists".into(), first(50), None),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.get("spotify:track:madeUpTrack11".into(), None),
        Err(Error::AuthorisationNeeded)
    );

    // Another account signs in. The source asks everything again.
    world.api.at(
        "/v1/me",
        Route::One(object!({"id": "someoneelse", "account_id": "madeUpAccount2"})),
    );
    world.api.will_say(common::json(
        200,
        "{\"access_token\":\"made-up-access-b\",\"refresh_token\":\"made-up-refresh-b\",\"expires_in\":3600}",
    ));
    let app = App {
        client_id: "0123456789abcdef0123456789abcdef".into(),
        redirect: REDIRECT.into(),
    };
    let pending = begin(
        &app,
        &Hosts::default(),
        &[1; pkce::VERIFIER_BYTES],
        "made-up-state",
    );
    let signed_in = source
        .with_client(|client| client.finish(&pending, "?code=made-up-code&state=made-up-state"))
        .unwrap();
    assert_eq!(signed_in.who.unwrap().account, "madeUpAccount2");
    let before = world.api.asked().len();
    assert_eq!(own(&mut source), [true, true, true]);
    let asked = world.api.asked();
    assert!(
        (asked[before..].iter()).any(|path| path.starts_with("/v1/me/playlists")),
        "the playlists are asked for again"
    );
    assert_eq!(
        world.api.seen().last().unwrap().header("authorization"),
        Some("Bearer made-up-access-b")
    );
    // The album is asked for again too.
    let before = world.api.asked().len();
    listed(&mut source, "spotify:album:madeUpAlbum1");
    assert_eq!(world.api.asked().len(), before + 2);
}

/// Waits until the stand-in has been asked so many times.
fn until_asked(api: &Host, times: usize) {
    until("the service to be asked", || {
        (api.asked().len() >= times).then_some(())
    });
}

/// Waits until the worker has dealt with every question the source has asked.
fn until_answered(source: &Spotify) {
    until("the worker to answer", || {
        (source.questions_open() == 0).then_some(())
    });
}

/// Asks as the host does, again while the answer has not come.
fn settled<T>(mut ask: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
    until("an answer", || match ask() {
        Err(Error::Timeout) => None,
        answer => Some(answer),
    })
}

#[test]
fn an_old_failure_is_not_said_in_place_of_an_answer() {
    let world = World::new();
    world.api.at("/v1/me/albums", refusal(503));
    let mut source = Spotify::new(world.client());
    let albums = |source: &mut Spotify| source.children("library/albums".into(), first(50), None);
    assert_eq!(albums(&mut source), Err(Error::Timeout));
    until_answered(&source);
    // Nobody asked for a long while. The failure of then says nothing of now: the question is asked again.
    world.later(3600);
    world
        .api
        .at("/v1/me/albums", paged(vec![object!({"album": album(1)})]));
    assert_eq!(albums(&mut source), Err(Error::Timeout));
    until_answered(&source);
    assert_eq!(albums(&mut source).unwrap().items.len(), 1);
    assert_eq!(world.api.asked().len(), 2);

    // A failure that is asked for soon is said, once.
    world.api.at("/v1/me/shows", refusal(503));
    let shows = |source: &mut Spotify| source.children("library/shows".into(), first(50), None);
    assert_eq!(shows(&mut source), Err(Error::Timeout));
    until_answered(&source);
    assert_eq!(
        shows(&mut source),
        Err(Error::Unreachable("the service answered 503".into()))
    );
    assert_eq!(shows(&mut source), Err(Error::Timeout));
}

#[test]
fn a_request_under_way_holds_up_neither_a_sign_in_nor_more_than_one_request() {
    const WAITING: usize = jukelet_plugin_spotify::QUESTIONS_WAITING;
    let world = World::new();
    world.api.at(
        "/v1/me/shows",
        Route::One(object!({"items": [], "next": null})),
    );
    let held = world.api.hold();
    let mut source = Spotify::new(world.client());
    assert_eq!(
        source.children("library/shows".into(), first(50), None),
        Err(Error::Timeout)
    );
    until_asked(&world.api, 1);
    // While that request is under way, more questions than may wait are asked.
    let asked = |source: &mut Spotify, number: usize| {
        source.children(
            format!("spotify:album:madeUpNowhere{number}"),
            first(50),
            None,
        )
    };
    for number in 0..2 * WAITING {
        assert_eq!(asked(&mut source, number), Err(Error::Timeout));
    }
    assert_eq!(source.questions_open(), WAITING);
    // The account's client answers meanwhile: nothing of a sign-in waits for the source's requests.
    assert!(
        source
            .with_client(|client| client.standing())
            .unwrap()
            .is_some()
    );
    assert!(source.with_client(|client| client.not_kept()).is_none());
    assert_eq!(world.api.asked().len(), 1, "one request at a time");
    // Only as many as may wait were taken, and they are asked one after another, in their order.
    held.let_go();
    until_answered(&source);
    let sent = world.api.asked();
    assert_eq!(sent.len(), WAITING);
    assert_eq!(sent[1], "/v1/albums/madeUpNowhere0");
    assert_eq!(sent[2], "/v1/albums/madeUpNowhere1");
    // One that found no room is taken when it is asked again.
    assert_eq!(asked(&mut source, 60), Err(Error::Timeout));
    assert_eq!(settled(|| asked(&mut source, 60)), Err(Error::NotFound));
    assert_eq!(world.api.asked().len(), WAITING + 1);
}

#[test]
fn a_source_that_is_dropped_asks_nothing_more() {
    let world = World::new();
    let held = world.api.hold();
    let mut source = Spotify::new(world.client());
    for shelf in ["library/shows", "library/albums", "library/playlists"] {
        assert_eq!(
            source.children(shelf.into(), first(50), None),
            Err(Error::Timeout)
        );
    }
    until_asked(&world.api, 1);
    drop(source);
    held.let_go();
    // The request under way ends; the questions that waited are not asked. Were they, they would be within
    // this time on a machine that is not busy; on a busy one the check only says less.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(world.api.asked().len(), 1);
}

#[test]
fn a_panic_around_a_request_costs_that_question_only() {
    let world = World::new();
    let held = world.api.hold();
    let mut source = Spotify::new(world.client());
    let albums = |source: &mut Spotify| source.children("library/albums".into(), first(50), None);
    let shows = |source: &mut Spotify| source.children("library/shows".into(), first(50), None);
    assert_eq!(albums(&mut source), Err(Error::Timeout));
    assert_eq!(shows(&mut source), Err(Error::Timeout));
    until_asked(&world.api, 1);
    // What the worker calls after the request panics, for this question and for the one that waits.
    world.clock_fails.store(true, Ordering::SeqCst);
    held.let_go();
    // Neither is left as asked for ever: the worker lives, and took the second after the first.
    until_answered(&source);
    world.clock_fails.store(false, Ordering::SeqCst);
    // Both are asked again and answered.
    assert_eq!(settled(|| albums(&mut source)).unwrap().items.len(), 2);
    assert!(settled(|| shows(&mut source)).is_ok());
}

/// A source asked as the host asks it: again when the answer has not come, and after the wait a refusal names. An
/// answer that does not come for a while was held back by the plugin's own count: a second passes on the clock.
struct Patient {
    source: Spotify,
    now: Arc<AtomicU64>,
    waited: u32,
}

/// How many times a [`Patient`] asks before a second passes on the clock.
const ASKED_IN_A_SECOND: u32 = 20;

impl Patient {
    fn ask<T>(
        &mut self,
        mut ask: impl FnMut(&mut Spotify) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let began = std::time::Instant::now();
        let mut asked = 0;
        loop {
            match ask(&mut self.source) {
                Err(Error::Timeout) => {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    asked += 1;
                    if asked % ASKED_IN_A_SECOND == 0 {
                        self.waited += 1;
                        self.now.fetch_add(1, Ordering::SeqCst);
                    }
                }
                Err(Error::RateLimited(seconds)) => {
                    self.waited += 1;
                    self.now.fetch_add(u64::from(seconds), Ordering::SeqCst);
                }
                answer => return answer,
            }
            assert!(began.elapsed() < std::time::Duration::from_secs(120));
        }
    }
}

impl Source for Patient {
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Item>, Error> {
        self.ask(|source| source.roots(None))
    }
    fn get(
        &mut self,
        id: String,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Item, Error> {
        self.ask(|source| source.get(id.clone(), None))
    }
    fn children(
        &mut self,
        id: String,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.ask(|source| source.children(id.clone(), page.clone(), None))
    }
    fn forms(
        &mut self,
        id: String,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.ask(|source| source.forms(id.clone(), None))
    }
    fn artwork(
        &mut self,
        id: String,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::types::Picture, Error> {
        self.ask(|source| source.artwork(id.clone(), None))
    }
    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.ask(|source| source.search(query.clone(), kinds.clone(), page.clone(), None))
    }
    fn set_favourite(
        &mut self,
        id: String,
        favourite: bool,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<(), Error> {
        self.ask(|source| source.set_favourite(id.clone(), favourite, None))
    }
    fn tree(&mut self) -> Option<&mut dyn jukelet_plugin_api::tree_provider::TreeProvider> {
        Some(self)
    }
}

impl jukelet_plugin_api::tree_provider::TreeProvider for Patient {
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<jukelet_plugin_api::tree_provider::Node>, Error> {
        self.ask(|source| tree_of(source).roots(None))
    }
    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<jukelet_plugin_api::tree_provider::NodePage, Error> {
        self.ask(|source| tree_of(source).child_nodes(key.clone(), page.clone(), None))
    }
    fn entries(
        &mut self,
        key: String,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.ask(|source| tree_of(source).entries(key.clone(), page.clone(), None))
    }
    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.ask(|source| {
            tree_of(source).entries_by_prefix(key.clone(), prefix.clone(), page.clone(), None)
        })
    }
}

#[test]
fn the_suites_pass_on_the_sources_own_thread_within_its_own_ceilings() {
    // The source as the node has it: asked on its worker, with the ceilings of requests the plugin sets itself.
    let world = World::over(service(), TESTED);
    let mut patient = Patient {
        source: Spotify::new(world.client()).with_audiobooks(true),
        now: world.now.clone(),
        waited: 0,
    };
    jukelet_sdk::source::check(&mut patient, "spotify:track:made-up");
    jukelet_sdk::tree::check(&mut patient, "library/else");
    assert!(patient.waited > 0, "the ceilings were met and waited out");
}

#[test]
fn an_answer_that_comes_after_the_account_changed_is_dropped() {
    let world = World::new();
    let shows_are = |shows: Vec<Value>| {
        world.api.at(
            "/v1/me/shows",
            Route::One(object!({"items": shows, "next": null})),
        );
    };
    // The account before has no shows.
    shows_are(Vec::new());
    let held = world.api.hold();
    let mut source = Spotify::new(world.client());
    let shows = |source: &mut Spotify| source.children("library/shows".into(), first(50), None);
    assert_eq!(shows(&mut source), Err(Error::Timeout));
    until_asked(&world.api, 1);
    // While the request is under way the source is told that the account may be another, one with a show. The
    // answer on its way is of the account before.
    shows_are(vec![object!({"show": show()})]);
    source.forget_answers();
    assert_eq!(shows(&mut source), Err(Error::Timeout));
    held.let_go();
    // It was not kept: what is said is the answer to the question asked after.
    assert_eq!(settled(|| shows(&mut source)).unwrap().items.len(), 1);
    assert_eq!(world.api.asked().len(), 2);
}

#[test]
fn a_source_of_several_accounts_says_which_are_signed_in_and_answers_for_the_default_one_unnamed() {
    let world = World::new();
    let clients = || {
        vec![
            ("kids".to_owned(), world.client_of("kids")),
            (ACCOUNT.to_owned(), world.client_of(ACCOUNT)),
        ]
    };
    let mut source = Accounts::with(clients(), ACCOUNT, random(), Spotify::answering_at_once)
        .expect("the source");
    assert_eq!(source.keys().collect::<Vec<_>>(), [ACCOUNT, "kids"]);
    // Who is signed in is read from the tokens that are kept: the service is not asked.
    let state = |account: &str, authorised| AccountState {
        account: account.into(),
        authorised,
        expires_at: None,
        not_kept: None,
        expires_unknown: None,
    };
    // An account that is signed in is said with the day its sign-in is taken to end (D175).
    let mut family = state(ACCOUNT, true);
    family.expires_at = Some(START + 180 * 24 * 60 * 60);
    assert_eq!(source.accounts(), Ok(vec![family, state("kids", false)]));
    assert_eq!(world.api.asked(), [] as [&str; 0]);
    // A call that names no account is answered from the default account's library, asked with its token.
    let albums = source
        .children("library/albums".into(), first(50), None)
        .unwrap();
    assert_eq!(albums.items.len(), 2);
    assert_eq!(
        world.api.seen().last().unwrap().header("authorization"),
        Some("Bearer made-up-access")
    );
    assert!(source.tree().is_some());
    // An account that signs out is said so at the next asking; kept tokens that cannot be read are no sign-in.
    source.client(ACCOUNT).unwrap().forget().unwrap();
    (world.store.clone()).save("kids", "not tokens").unwrap();
    assert_eq!(
        source.accounts(),
        Ok(vec![state(ACCOUNT, false), state("kids", false)])
    );
    assert_eq!(
        source.children("library/shows".into(), first(50), None),
        Err(Error::AuthorisationNeeded)
    );
    assert!(source.client("someone").is_none());

    // The default account is one of the accounts, and an account is there once.
    assert!(Accounts::new(clients(), "someone", random()).is_err());
    let twice = clients().into_iter().chain(clients()).collect();
    assert!(Accounts::new(twice, ACCOUNT, random()).is_err());
}

/// Bytes that are not random, for sign-ins whose addresses a test reads.
fn random() -> Random {
    Arc::new(|bytes: &mut [u8]| {
        bytes.fill(7);
        Ok(())
    })
}

/// Bytes that differ from one sign-in to the next, as random bytes do.
fn counting() -> Random {
    let count = std::sync::atomic::AtomicU8::new(0);
    Arc::new(move |bytes: &mut [u8]| {
        bytes.fill(count.fetch_add(1, Ordering::SeqCst));
        Ok(())
    })
}

/// What the stand-in's token endpoint says to a code it takes.
fn tokens_given() -> common::Reply {
    common::json(
        200,
        "{\"access_token\":\"made-up-access-k\",\"refresh_token\":\"made-up-refresh-k\",\"expires_in\":3600}",
    )
}

#[test]
fn an_account_is_signed_in_through_the_source() {
    let world = World::new();
    let clients = vec![
        ("kids".to_owned(), world.client_of("kids")),
        (ACCOUNT.to_owned(), world.client_of(ACCOUNT)),
    ];
    let mut source =
        Accounts::with(clients, ACCOUNT, random(), Spotify::answering_at_once).expect("the source");
    let kids = || "kids".to_owned();
    assert_eq!(
        source.continue_auth(kids(), "anything".into()),
        Err(AuthError::NotBegun)
    );
    // The suites hold for the source of several accounts, the rules of a sign-in among them: as the service is, a
    // listener signs in over `https`.
    let over_https = |account: &str| {
        let client = world.client_at(account, "https://accounts.example");
        (account.to_owned(), client)
    };
    let mut as_the_service = Accounts::with(
        vec![over_https("kids"), over_https(ACCOUNT)],
        ACCOUNT,
        random(),
        Spotify::answering_at_once,
    )
    .expect("the source");
    jukelet_sdk::source::check(&mut as_the_service, "spotify:track:made-up");

    // Beginning asks the service nothing: the address is made here.
    let asked = world.api.asked().len();
    let begun = source.begin_auth(kids(), fresh()).unwrap();
    assert_eq!(begun.bring_back, BringBack::RedirectedAddress);
    assert!(
        begun.open.contains("code_challenge_method=S256"),
        "{}",
        begun.open
    );
    assert_eq!(world.api.asked().len(), asked);
    let state = |open: &str| {
        let (_, state) = open.split_once("state=").expect("a state");
        state.split('&').next().unwrap().to_owned()
    };
    let back = |open: &str| format!("{REDIRECT}?code=made-up-code&state={}", state(open));

    // What is not the answer is said at once, and the sign-in still waits.
    for wrong in [
        "",
        "made-up-code",
        "https://example.org/?code=made-up",
        &format!("{REDIRECT}?code=made-up&state=other"),
        &format!("{REDIRECT}?code=made-up"),
    ] {
        assert!(
            matches!(
                source.continue_auth(kids(), wrong.to_owned()),
                Err(AuthError::NotTheAnswer(_))
            ),
            "{wrong}"
        );
    }
    assert_eq!(world.api.asked().len(), asked);

    // A service that is not well leaves the sign-in waiting: the same answer is brought again.
    let finish = |source: &mut Accounts, input: &str| {
        assert_eq!(
            source.continue_auth(kids(), input.to_owned()),
            Err(AuthError::Failed(Error::Timeout)),
            "the first answer does not wait for the service"
        );
        until("the sign-in's outcome", || {
            match source.continue_auth(kids(), input.to_owned()) {
                Err(AuthError::Failed(Error::Timeout)) => None,
                outcome => Some(outcome),
            }
        })
    };
    world.api.will_say(common::json(503, "{}"));
    assert!(matches!(
        finish(&mut source, &back(&begun.open)),
        Err(AuthError::Failed(Error::Unreachable(_)))
    ));
    world.api.will_say(tokens_given());
    let signed_in = finish(&mut source, &back(&begun.open)).unwrap();
    assert_eq!(signed_in.who.as_deref(), Some("Made Up"));
    let said = source.accounts().unwrap();
    assert_eq!(said[1].account, "kids");
    assert!(said[1].authorised);
    assert_eq!(said[1].expires_at, Some(START + 180 * 24 * 60 * 60));
    assert_eq!(said[1].not_kept, None);
    // The token was asked for with the proof key, without a secret.
    let token = (world.api.seen().into_iter())
        .rfind(|seen| seen.line.contains("/api/token"))
        .unwrap();
    assert!(token.field("code_verifier").is_some());
    assert_eq!(token.field("client_secret"), None);
    // That the account is signed in stays the answer to whatever is brought for it, as when the first answer was
    // lost on its way or the address is pasted a second time with a space after it; the service is not asked again.
    let asked = world.api.asked().len();
    for brought in [
        back(&begun.open),
        format!("{} x", back(&begun.open)),
        String::new(),
    ] {
        let again = source.continue_auth(kids(), brought).unwrap();
        assert_eq!(again.who.as_deref(), Some("Made Up"));
    }
    assert_eq!(world.api.asked().len(), asked);

    // A sign-in the listener did not agree to, and a code the service does not take, end the sign-in.
    let begun = source.begin_auth(kids(), fresh()).unwrap();
    let denied = format!(
        "{REDIRECT}?error=access_denied&state={}",
        state(&begun.open)
    );
    assert!(matches!(
        source.continue_auth(kids(), denied),
        Err(AuthError::Refused(_))
    ));
    assert_eq!(
        source.continue_auth(kids(), back(&begun.open)),
        Err(AuthError::NotBegun)
    );
    let begun = source.begin_auth(kids(), fresh()).unwrap();
    world
        .api
        .will_say(common::json(400, "{\"error\":\"invalid_grant\"}"));
    assert!(matches!(
        finish(&mut source, &back(&begun.open)),
        Err(AuthError::Refused(_))
    ));
    assert_eq!(
        source.continue_auth(kids(), back(&begun.open)),
        Err(AuthError::NotBegun)
    );
    // The account stays signed in as it was.
    assert!(source.accounts().unwrap()[1].authorised);
    assert_eq!(
        source.begin_auth("nobody".into(), fresh()),
        Err(Error::NotFound)
    );
}

/// Whether the tokens of the stand-in's first answer or of its second are kept for an account.
fn tokens_of(letter: char) -> common::Reply {
    let body = format!(
        "{{\"access_token\":\"made-up-access-{letter}\",\"refresh_token\":\"made-up-refresh-{letter}\",\
         \"expires_in\":3600}}"
    );
    (200, vec!["Content-Type: application/json"], body)
}

#[test]
fn a_sign_in_begun_again_takes_the_place_of_one_that_is_being_checked() {
    let world = World::new();
    let mut source = Accounts::with(
        vec![(ACCOUNT.to_owned(), world.client())],
        ACCOUNT,
        counting(),
        Spotify::answering_at_once,
    )
    .expect("the source");
    let kids = || ACCOUNT.to_owned();
    let back = |open: &str, code: &str| {
        let (_, state) = open.split_once("state=").expect("a state");
        let state = state.split('&').next().unwrap();
        format!("{REDIRECT}?code={code}&state={state}")
    };
    let token_requests = || {
        (world.api.seen().iter())
            .filter(|seen| seen.line.contains("/api/token"))
            .count()
    };

    // What was brought back for the first sign-in is on its way to the service, which is slow to answer.
    let first = source.begin_auth(kids(), fresh()).unwrap();
    let held = world.api.hold();
    world.api.will_say(tokens_of('a'));
    assert_eq!(
        source.continue_auth(kids(), back(&first.open, "made-up-one")),
        Err(AuthError::Failed(Error::Timeout))
    );
    until("the token endpoint to be asked", || {
        (token_requests() == 1).then_some(())
    });

    // The sign-in is begun again meanwhile, as by someone who lost the address. What is brought back for the new
    // one waits for the request under way: one thread asks for an account at a time.
    let second = source.begin_auth(kids(), fresh()).unwrap();
    assert_ne!(first.open, second.open);
    for _ in 0..3 {
        assert_eq!(
            source.continue_auth(kids(), back(&second.open, "made-up-two")),
            Err(AuthError::Failed(Error::Timeout))
        );
    }
    assert_eq!(token_requests(), 1);

    // The service answers the first with tokens: they are not kept, and the account is not signed in by them.
    held.let_go();
    world.api.will_say(tokens_of('b'));
    let signed_in = until("the second sign-in's outcome", || {
        match source.continue_auth(kids(), back(&second.open, "made-up-two")) {
            Err(AuthError::Failed(Error::Timeout)) => None,
            outcome => Some(outcome),
        }
    })
    .unwrap();
    assert_eq!(signed_in.who.as_deref(), Some("Made Up"));
    assert_eq!(token_requests(), 2);
    let codes: Vec<_> = (world.api.seen().iter())
        .filter(|seen| seen.line.contains("/api/token"))
        .filter_map(|seen| seen.field("code"))
        .collect();
    assert_eq!(codes, ["made-up-one", "made-up-two"]);
    let kept = world
        .store
        .kept()
        .expect("the tokens of the second sign-in");
    assert_eq!(kept.refresh, "made-up-refresh-b");
    // Who signed in was asked once, with the tokens of the second: nothing was done with those of the first.
    let asked = world.api.asked();
    assert_eq!(asked.iter().filter(|path| *path == "/v1/me").count(), 1);
    // "Signed in" is the answer for as long as the account is: once its sign-in is over, as when the service
    // refuses its refresh token, what is brought without a new beginning is answered `not-begun`.
    let again = source.continue_auth(kids(), String::new()).unwrap();
    assert_eq!(again.who.as_deref(), Some("Made Up"));
    world.later(2 * 3600);
    world
        .api
        .will_say(common::json(400, "{\"error\":\"invalid_grant\"}"));
    let mut client = source.client(ACCOUNT).unwrap();
    assert!(client.me().is_err());
    assert!(!source.accounts().unwrap()[0].authorised);
    assert_eq!(
        source.continue_auth(kids(), back(&second.open, "made-up-two")),
        Err(AuthError::NotBegun)
    );
    // What was brought back for the first sign-in is not the answer of the second.
    let third = source.begin_auth(kids(), fresh()).unwrap();
    assert!(matches!(
        source.continue_auth(kids(), back(&first.open, "made-up-one")),
        Err(AuthError::NotTheAnswer(_))
    ));
    drop(third);

    // Signed out, the account's tokens are forgotten and it waits for a sign-in; what was begun is over. A second
    // sign-out is no failure, and an account the source does not have is not signed out.
    for _ in 0..2 {
        assert_eq!(source.end_auth(kids()), Ok(()));
    }
    assert!(world.store.kept().is_none());
    assert!(!source.accounts().unwrap()[0].authorised);
    assert_eq!(
        source.continue_auth(kids(), back(&second.open, "made-up-two")),
        Err(AuthError::NotBegun)
    );
    assert_eq!(source.end_auth("nobody".into()), Err(Error::NotFound));

    // A sign-out while the service is asked about a sign-in ends that sign-in too: its tokens are not kept.
    let begun = source.begin_auth(kids(), fresh()).unwrap();
    let held = world.api.hold();
    world.api.will_say(tokens_of('c'));
    assert_eq!(
        source.continue_auth(kids(), back(&begun.open, "made-up-three")),
        Err(AuthError::Failed(Error::Timeout))
    );
    until("the token endpoint to be asked", || {
        (token_requests() == 3).then_some(())
    });
    assert_eq!(source.end_auth(kids()), Ok(()));
    held.let_go();
    let after = until("the check to end", || {
        match source.continue_auth(kids(), back(&begun.open, "made-up-three")) {
            Err(AuthError::Failed(Error::Timeout)) => None,
            outcome => Some(outcome),
        }
    });
    assert_eq!(after, Err(AuthError::NotBegun));
    assert!(world.store.kept().is_none());
    assert!(!source.accounts().unwrap()[0].authorised);
}

/// A stand-in for the service as another account sees it: one saved album, which the first account's service has
/// too, and nothing else.
fn service_of_the_kids() -> Host {
    let api = Host::start();
    api.at(
        "/v1/me",
        Route::One(object!({"id": "madeupkid", "account_id": "madeUpAccount3"})),
    );
    api.at(
        "/v1/me/albums",
        paged(vec![
            object!({"added_at": "2026-11-02T10:00:00Z", "album": album(3)}),
        ]),
    );
    api.at(
        "/v1/albums/madeUpAlbum3",
        Route::One(with(
            album(3),
            "tracks",
            object!({"items": [], "next": null}),
        )),
    );
    // Two things the family's account has too, as the service says them to this account: a track it may not
    // play, and a playlist that is the family's.
    api.at(
        "/v1/tracks/madeUpTrack11",
        Route::One(with(
            whole(track(11), album(1)),
            "is_playable",
            false.into(),
        )),
    );
    api.at(
        "/v1/playlists/madeUpList1",
        Route::One(playlist(1, "madeupuser", false)),
    );
    api
}

/// The source of three accounts: the family's and the kids', signed in at stand-ins of their own, and a guest's,
/// which is not signed in.
fn of_three(world: &World, kids: &Host) -> Accounts {
    let kept = Kept {
        access: "made-up-access-kids".into(),
        access_until: START + 100 * REMEMBERED,
        refresh: "made-up-refresh-kids".into(),
        signed_in: START,
        scope: "user-library-read".into(),
        day_unsure: false,
        app: None,
    };
    (world.store.clone()).save("kids", &kept.to_text()).unwrap();
    let clients = vec![
        ("kids".to_owned(), world.client_over("kids", kids)),
        (ACCOUNT.to_owned(), world.client_of(ACCOUNT)),
        ("guest".to_owned(), world.client_of("guest")),
    ];
    Accounts::with(clients, ACCOUNT, random(), Spotify::answering_at_once).expect("the source")
}

#[test]
fn the_source_of_several_accounts_passes_the_suites_of_the_account_of_a_call() {
    let world = World::new();
    let kids = service_of_the_kids();
    let mut source = of_three(&world, &kids);
    jukelet_sdk::source::check_account_of_a_call(&mut source);
    jukelet_sdk::tree::check_account_of_a_call(&mut source);
    // The roots are the plugin's own shelves: what the suites ask is answered without the service, so an account
    // that is not signed in is refused before anything is asked.
    assert_eq!(world.api.asked(), [] as [&str; 0]);
    assert_eq!(kids.asked(), [] as [&str; 0]);
}

#[test]
fn a_call_is_answered_from_the_library_of_the_account_it_names() {
    let world = World::new();
    let kids = service_of_the_kids();
    let mut source = of_three(&world, &kids);
    let whom = |account: &str| Some(account.to_owned());
    let albums = |source: &mut Accounts, account: Option<String>| {
        source
            .children("library/albums".into(), first(50), account)
            .map(|page| {
                (page.items.iter())
                    .map(|item| item.external.clone())
                    .collect::<Vec<_>>()
            })
    };

    // The shelf of saved albums holds what the account saved, asked with the account's token.
    assert_eq!(
        albums(&mut source, whom("kids")),
        Ok(vec!["spotify:album:madeUpAlbum3".to_owned()])
    );
    assert_eq!(world.api.asked(), [] as [&str; 0]);
    assert_eq!(
        kids.seen().last().unwrap().header("authorization"),
        Some("Bearer made-up-access-kids")
    );
    let family = albums(&mut source, whom(ACCOUNT)).unwrap();
    assert_eq!(
        family,
        ["spotify:album:madeUpAlbum1", "spotify:album:madeUpAlbum2"]
    );
    // A call that names nobody is answered for the default account.
    assert_eq!(albums(&mut source, None), Ok(family));
    // The tree is the account's too.
    let entries = (source.tree().unwrap())
        .entries("library/albums".into(), first(50), whom("kids"))
        .unwrap();
    assert_eq!(titles(&entries.items), ["Made-up Album 3"]);

    // An item that both accounts can read is described alike, each asking its own service; one that an account
    // cannot read is not found for it, though the other was told of it a moment ago.
    let third = "spotify:album:madeUpAlbum3";
    let for_the_kids = source.get(third.into(), whom("kids")).unwrap();
    assert_eq!(source.get(third.into(), whom(ACCOUNT)), Ok(for_the_kids));
    assert!(
        (world.api.asked().iter()).any(|path| path.starts_with("/v1/albums/madeUpAlbum3")),
        "what the kids' account learnt is not said to the family's: {:?}",
        world.api.asked()
    );
    let first_album = "spotify:album:madeUpAlbum1";
    assert!(source.get(first_album.into(), whom(ACCOUNT)).is_ok());
    assert_eq!(
        source.get(first_album.into(), whom("kids")),
        Err(Error::NotFound)
    );
    assert_eq!(
        source.forms("spotify:track:madeUpTrack21".into(), whom("kids")),
        Err(Error::NotFound)
    );

    // An account that is not signed in, or that the source does not have, needs a sign-in, and the service is
    // not asked for it.
    let (before, before_kids) = (world.api.asked().len(), kids.asked().len());
    for account in ["guest", "nobody"] {
        assert_eq!(
            albums(&mut source, whom(account)),
            Err(Error::AuthorisationNeeded),
            "{account}"
        );
        assert_eq!(
            source.roots(whom(account)),
            Err(Error::AuthorisationNeeded),
            "{account}"
        );
        assert_eq!(
            source.tree().unwrap().roots(whom(account)),
            Err(Error::AuthorisationNeeded),
            "{account}"
        );
    }
    assert_eq!(
        (world.api.asked().len(), kids.asked().len()),
        (before, before_kids)
    );

    // An account that signs out needs a sign-in from then on; the other goes on.
    source.client(ACCOUNT).unwrap().forget().unwrap();
    assert_eq!(
        albums(&mut source, whom(ACCOUNT)),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(albums(&mut source, None), Err(Error::AuthorisationNeeded));
    assert_eq!(
        albums(&mut source, whom("kids")),
        Ok(vec![third.to_owned()])
    );
}

#[test]
fn every_item_of_the_service_says_how_long_it_may_be_kept_and_what_the_terms_ask() {
    let world = World::new();
    let mut source = world.source();
    let mut seen = 0;
    for shelf in Source::roots(&mut source, None).unwrap() {
        // A shelf is the plugin's own: nothing is asked of it, and the host keeps it by its own rule.
        assert_eq!(shelf.policy, ContentPolicy::default(), "{}", shelf.external);
        assert_eq!(shelf.cache_for, None, "{}", shelf.external);
        for item in listed(&mut source, &shelf.external) {
            let inside = match item.has_children {
                true => listed(&mut source, &item.external),
                false => Vec::new(),
            };
            for item in inside.into_iter().chain([item]) {
                assert_eq!(item.policy, ASKED, "{}", item.external);
                assert_eq!(item.cache_for, A_DAY, "{}", item.external);
                seen += 1;
            }
        }
    }
    assert!(seen > 10, "the stand-in's library was walked: {seen}");
}

/// What an item is does not depend on the account that asks (D183, D194): a track the service marks as not
/// playable for one account, and a playlist one account owns and another only follows, are described alike for
/// both, with a form to play and as something that opens. The host keeps one description of an item, whichever
/// account's it was told first.
#[test]
fn a_track_and_a_playlist_are_described_alike_whichever_account_asks() {
    let world = World::new();
    let kids = service_of_the_kids();
    let mut source = of_three(&world, &kids);
    let whom = |account: &str| Some(account.to_owned());
    let track = "spotify:track:madeUpTrack11";
    let for_the_family = source.get(track.into(), whom(ACCOUNT)).unwrap();
    let for_the_kids = source.get(track.into(), whom("kids")).unwrap();
    assert!(for_the_family.playable);
    assert_eq!(for_the_family, for_the_kids);
    assert_eq!(
        source.forms(track.into(), whom("kids")),
        source.forms(track.into(), whom(ACCOUNT))
    );
    assert_eq!(source.forms(track.into(), whom("kids")).unwrap().len(), 1);
    let list = "spotify:playlist:madeUpList1";
    let for_the_family = source.get(list.into(), whom(ACCOUNT)).unwrap();
    let for_the_kids = source.get(list.into(), whom("kids")).unwrap();
    assert!(for_the_family.has_children);
    assert_eq!(for_the_family, for_the_kids);
    for path in kids.asked().iter().chain(world.api.asked().iter()) {
        assert_ne!(path, "/v1/me", "who the account is does not matter to it");
    }
}

/// Where the tokens are kept cannot be asked: that is no reason to sign in again, and is said as what it is,
/// without the store's words, for a call and for the question which accounts are signed in. Nothing is asked of the
/// service meanwhile, and the account is signed in as before once the store answers.
#[test]
fn a_store_that_cannot_be_read_is_said_so_and_is_not_a_sign_out() {
    let world = World::new();
    let kids = service_of_the_kids();
    let mut source = of_three(&world, &kids);
    let signed_in = source.accounts().unwrap();
    world.store.cannot_be_read(true);
    let said = "what is kept of the sign-in of the account 'family' could not be read";
    assert_eq!(
        Source::roots(&mut source, Some(ACCOUNT.into())),
        Err(Error::Other(said.into()))
    );
    assert_eq!(
        source.get("spotify:album:madeUpAlbum1".into(), None),
        Err(Error::Other(said.into()))
    );
    assert_eq!(
        (source.tree().unwrap()).entries("library/albums".into(), first(50), Some("kids".into())),
        Err(Error::Other(said.replace("family", "kids")))
    );
    assert_eq!(source.accounts(), Err(Error::Other(said.into())));
    // An account the source does not have needs a sign-in all the same: no store is asked for it.
    assert_eq!(
        Source::roots(&mut source, Some("nobody".into())),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(world.api.asked(), [] as [&str; 0]);
    world.store.cannot_be_read(false);
    assert_eq!(source.accounts(), Ok(signed_in));
    assert!(Source::roots(&mut source, Some(ACCOUNT.into())).is_ok());
}

/// A sign-in under a key that was signed in before may be another person's at the service: the library of the
/// account asks everything again, with the new tokens, and says nothing of what it learnt for the one before.
#[test]
fn a_new_sign_in_under_the_same_key_starts_from_nothing_through_the_source() {
    let world = World::new();
    let clients = vec![(ACCOUNT.to_owned(), world.client_of(ACCOUNT))];
    let mut source =
        Accounts::with(clients, ACCOUNT, random(), Spotify::answering_at_once).expect("the source");
    let family = || Some(ACCOUNT.to_owned());
    let own = |source: &mut Accounts| {
        let lists = source
            .children("library/playlists".into(), first(50), family())
            .unwrap();
        (lists.items.iter())
            .map(|list| list.has_children)
            .collect::<Vec<_>>()
    };
    assert_eq!(own(&mut source), [true, true, true]);
    let album = "spotify:album:madeUpAlbum1";
    source.get(album.into(), family()).unwrap();

    // Someone else signs in under the key: the one the second playlist belongs to.
    world.api.at(
        "/v1/me",
        Route::One(object!({"id": "someoneelse", "account_id": "madeUpAccount2"})),
    );
    world.api.will_say(common::json(
        200,
        "{\"access_token\":\"made-up-access-b\",\"refresh_token\":\"made-up-refresh-b\",\"expires_in\":3600}",
    ));
    let begun = source.begin_auth(ACCOUNT.into(), fresh()).unwrap();
    // Beginning changes nothing yet: the account stands signed in as it was.
    assert_eq!(own(&mut source), [true, true, true]);
    let (_, state) = begun.open.split_once("state=").expect("a state");
    let state = state.split('&').next().unwrap();
    let back = format!("{REDIRECT}?code=made-up-code&state={state}");
    let outcome = until("the sign-in's outcome", || {
        match source.continue_auth(ACCOUNT.into(), back.clone()) {
            Err(AuthError::Failed(Error::Timeout)) => None,
            outcome => Some(outcome),
        }
    });
    assert!(outcome.is_ok(), "{outcome:?}");

    let before = world.api.asked().len();
    assert_eq!(own(&mut source), [true, true, true]);
    source.get(album.into(), family()).unwrap();
    let asked = world.api.asked()[before..].to_vec();
    assert!(
        asked
            .iter()
            .any(|path| path.starts_with("/v1/me/playlists"))
            && asked
                .iter()
                .any(|path| path.starts_with("/v1/albums/madeUpAlbum1")),
        "everything is asked again: {asked:?}"
    );
    for seen in &world.api.seen()[before..] {
        assert_eq!(
            seen.header("authorization"),
            Some("Bearer made-up-access-b"),
            "{}",
            seen.line
        );
    }
}

#[test]
fn a_search_asks_one_kind_at_a_time_ten_results_a_request() {
    let world = World::new();
    let mut source = world.source();
    jukelet_sdk::source::check_search(&mut source, "Made-up");

    let asked = world.api.asked().len();
    let found = source
        .search("album".into(), Vec::new(), first(50), None)
        .unwrap();
    // No artist is named so: the first page is the albums', found after the artists' gave nothing.
    assert_eq!(
        titles(&found.items),
        ["Made-up Album 1", "Made-up Album 2", "Made-up Album 3"]
    );
    assert_eq!(found.next.as_deref(), Some("2:0"));
    assert_eq!(
        world.api.asked()[asked..],
        [
            "/v1/search?q=album&type=artist&limit=10&offset=0",
            "/v1/search?q=album&type=album&limit=10&offset=0",
        ]
    );
    // An album found is kept under its artist, and its tracks are listed without asking for it again.
    assert_eq!(found.items[0].ancestors, ["spotify:artist:madeUpArtist1"]);
    let before = world.api.asked().len();
    listed(&mut source, "spotify:album:madeUpAlbum3");
    assert_eq!(
        world.api.asked()[before..],
        ["/v1/albums/madeUpAlbum3/tracks?limit=50&offset=0"]
    );

    // The same search is said as it was, whatever order its kinds are named in.
    let shows = source
        .search(
            " made-up show ".into(),
            vec![ItemKind::Podcast, ItemKind::Podcast],
            first(10),
            None,
        )
        .unwrap();
    assert_eq!(titles(&shows.items), ["Made-up Show"]);
    assert_eq!(shows.next, None);
    let asked = world.api.asked().len();
    let again = source
        .search(
            "made-up show".into(),
            vec![ItemKind::Podcast],
            first(10),
            None,
        )
        .unwrap();
    assert_eq!(again, shows);
    assert_eq!(world.api.asked().len(), asked, "remembered");
    assert!(
        world
            .api
            .asked()
            .last()
            .unwrap()
            .contains("q=made-up%20show&type=show&limit=10"),
        "{:?}",
        world.api.asked().last()
    );

    // An audiobook is found as an album; kinds the service has none of, and spaces, find nothing without asking.
    let books = source
        .search("book".into(), vec![ItemKind::Album], first(10), None)
        .unwrap();
    assert_eq!(
        (books.items.iter().map(|item| item.external.as_str())).collect::<Vec<_>>(),
        ["spotify:audiobook:madeUpBook1"]
    );
    let asked = world.api.asked().len();
    for (query, kinds) in [
        (
            "album",
            vec![ItemKind::Station, ItemKind::Folder, ItemKind::File],
        ),
        ("   ", Vec::new()),
    ] {
        let nothing = source.search(query.into(), kinds, first(10), None).unwrap();
        assert_eq!(
            nothing,
            ItemPage {
                items: Vec::new(),
                next: None
            }
        );
    }
    assert_eq!(world.api.asked().len(), asked);
    // A cursor the source did not give is not one of its.
    for cursor in ["9:0", "nonsense", "0:1000"] {
        let page = Page {
            cursor: Some(cursor.into()),
            limit: 10,
        };
        assert_eq!(
            source.search("album".into(), Vec::new(), page, None),
            Err(Error::NotFound),
            "{cursor}"
        );
    }
}

#[test]
fn a_search_pages_through_the_kinds_and_their_results() {
    let world = World::new();
    let mut source = world.source();
    let mut found = Vec::new();
    let mut cursor = None;
    loop {
        let page = Page { cursor, limit: 2 };
        let listed = source
            .search("made-up".into(), Vec::new(), page, None)
            .unwrap();
        found.extend(listed.items.into_iter().map(|item| item.external));
        match listed.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(
        found,
        [
            "spotify:artist:madeUpArtist1",
            "spotify:album:madeUpAlbum1",
            "spotify:album:madeUpAlbum2",
            "spotify:album:madeUpAlbum3",
            "spotify:playlist:madeUpList1",
            "spotify:track:madeUpTrack11",
            "spotify:track:madeUpTrack21",
            "spotify:show:madeUpShow1",
            "spotify:audiobook:madeUpBook1",
        ]
    );
    // Every request asked for one kind and ten results at most.
    for asked in world.api.asked() {
        assert!(asked.contains("&limit=2&"), "{asked}");
    }
    let asked = world.api.asked().len();
    let many = Page {
        cursor: None,
        limit: 500,
    };
    source
        .search("made-up".into(), vec![ItemKind::Album], many, None)
        .unwrap();
    assert!(world.api.asked()[asked..][0].contains("&limit=10&"));
}

#[test]
fn a_favourite_is_marked_and_taken_away_at_the_account() {
    let world = World::new();
    let mut source = world.source();
    jukelet_sdk::source::check_favourite(
        &mut source,
        "spotify:track:madeUpTrack11",
        "nonsense",
        None,
    );
    let changes: Vec<String> = (world.api.seen().into_iter())
        .map(|seen| seen.line)
        .filter(|line| line.contains("/me/library"))
        .collect();
    let marked = "/v1/me/library?uris=spotify%3Atrack%3AmadeUpTrack11 HTTP/1.1";
    // Each mark is asked: the service keeps none twice, and the source does not remember one.
    assert_eq!(
        changes,
        [
            format!("PUT {marked}"),
            format!("PUT {marked}"),
            format!("DELETE {marked}"),
            format!("DELETE {marked}"),
        ]
    );

    // A shelf is the plugin's own: it cannot be marked, and one it does not have is not found.
    assert_eq!(
        source.set_favourite("library/albums".into(), true, None),
        Err(Error::NotSupported)
    );
    assert_eq!(
        source.set_favourite("library/else".into(), true, None),
        Err(Error::NotFound)
    );

    // What the shelves listed is asked for again after a mark.
    listed(&mut source, "library/albums");
    let asked = world.api.asked().len();
    listed(&mut source, "library/albums");
    assert_eq!(world.api.asked().len(), asked, "remembered");
    source
        .set_favourite("spotify:album:madeUpAlbum3".into(), true, None)
        .unwrap();
    listed(&mut source, "library/albums");
    assert_eq!(
        world.api.asked()[asked..],
        [
            "/v1/me/library?uris=spotify%3Aalbum%3AmadeUpAlbum3",
            "/v1/me/albums?limit=50&offset=0",
        ]
    );

    // A refusal of the service is said as the contract says it, as one of a list is. (The window of the marks sent
    // so far is let pass first.)
    world.later(WINDOW);
    world.api.at("/v1/me/library", refusal(403));
    assert_eq!(
        source.set_favourite("spotify:album:madeUpAlbum3".into(), false, None),
        Err(Error::Other(
            "the service refuses the account: made up: refused".into()
        ))
    );
}

#[test]
fn search_and_marks_pass_their_suites_on_the_sources_own_thread() {
    let world = World::over(service(), TESTED);
    let mut patient = Patient {
        source: Spotify::new(world.client()).with_audiobooks(true),
        now: world.now.clone(),
        waited: 0,
    };
    jukelet_sdk::source::check_search(&mut patient, "Made-up");
    jukelet_sdk::source::check_favourite(
        &mut patient,
        "spotify:album:madeUpAlbum1",
        "nonsense",
        None,
    );
}

#[test]
fn a_mark_is_never_answered_with_what_came_of_an_earlier_one() {
    let world = World::new();
    let mut source = Spotify::new(world.client());
    let id = || "spotify:track:madeUpTrack11".to_owned();
    let marks = |world: &World| {
        (world.api.seen().into_iter())
            .filter(|seen| seen.line.contains("/me/library"))
            .count()
    };
    // A mark under way, and the mark taken away before it is answered: the caller of the first moved on.
    let held = world.api.hold();
    assert_eq!(source.set_favourite(id(), true, None), Err(Error::Timeout));
    until_asked(&world.api, 1);
    assert_eq!(source.set_favourite(id(), false, None), Err(Error::Timeout));
    held.let_go();
    until_answered(&source);
    assert_eq!(source.set_favourite(id(), false, None), Ok(()));
    // Marked again: it is sent, not answered with what came of the first.
    assert_eq!(source.set_favourite(id(), true, None), Err(Error::Timeout));
    until_answered(&source);
    assert_eq!(source.set_favourite(id(), true, None), Ok(()));
    assert_eq!(marks(&world), 3);

    // So for a failure: one that came for a mark the caller moved on from is not said for the next.
    world.later(WINDOW);
    world.api.at("/v1/me/library", refusal(503));
    let held = world.api.hold();
    assert_eq!(source.set_favourite(id(), false, None), Err(Error::Timeout));
    until_asked(&world.api, 4);
    assert_eq!(source.set_favourite(id(), true, None), Err(Error::Timeout));
    held.let_go();
    until_answered(&source);
    world.api.at("/v1/me/library", Route::Changed);
    assert!(
        source.set_favourite(id(), true, None).is_err(),
        "its own failure"
    );
    assert_eq!(source.set_favourite(id(), false, None), Err(Error::Timeout));
    until_answered(&source);
    assert_eq!(source.set_favourite(id(), false, None), Ok(()));
}

#[test]
fn marks_one_after_another_leave_playback_its_requests() {
    let world = World::new();
    let mut source = world.source();
    let ids = (1..=jukelet_plugin_spotify::library::MARKS + 1)
        .map(|number| format!("spotify:track:madeUpMark{number}"))
        .collect::<Vec<_>>();
    for id in &ids[..jukelet_plugin_spotify::library::MARKS] {
        assert_eq!(source.set_favourite(id.clone(), true, None), Ok(()));
    }
    // One more within the window waits for the oldest to leave it; that is the plugin's own count, so the host hears
    // `timeout`, not a wait of the service's, and nothing is sent meanwhile.
    let last = ids.last().unwrap().clone();
    let sent = world.api.asked().len();
    assert_eq!(
        source.set_favourite(last.clone(), true, None),
        Err(Error::Timeout)
    );
    assert_eq!(world.api.asked().len(), sent);
    world.later(WINDOW);
    assert_eq!(source.set_favourite(last, true, None), Ok(()));
}

/// A mark the client holds back itself, while the service asked it to wait, was not sent, and does not count among
/// the marks of the window.
#[test]
fn a_mark_held_back_is_not_counted_among_those_sent() {
    let world = World::new();
    let mut source = world.source();
    let id = |number: usize| format!("spotify:track:madeUpHeld{number}");
    world.api.at("/v1/me/library", refusal(429));
    assert_eq!(
        source.set_favourite(id(0), true, None),
        Err(Error::RateLimited(60))
    );
    world.api.at("/v1/me/library", Route::Changed);
    world.later(40);
    let sent = world.api.asked().len();
    for number in 1..jukelet_plugin_spotify::library::MARKS {
        assert_eq!(
            source.set_favourite(id(number), true, None),
            Err(Error::RateLimited(20))
        );
    }
    assert_eq!(world.api.asked().len(), sent, "nothing is sent in the wait");
    world.later(20);
    for number in 1..=jukelet_plugin_spotify::library::MARKS {
        assert_eq!(
            source.set_favourite(id(number), true, None),
            Ok(()),
            "{number}"
        );
    }
}

/// The stand-in with `count` artists more, as a configuration that places many items has.
fn with_artists(api: Host, count: u32) -> Host {
    for number in 1..=count {
        let path = format!("/v1/artists/madeUpArtist{number}");
        api.at(&path, Route::One(artist(number)));
    }
    api
}

fn artist_id(number: u32) -> String {
    format!("spotify:artist:madeUpArtist{number}")
}

/// While the node describes the items it places, a hundred and more, a list that a press opens is asked as soon as
/// the request under way has its answer: before every description that waits (row D176, 2026-12-07).
#[test]
fn a_press_is_asked_before_the_descriptions_that_wait() {
    let world = World::over(
        with_artists(service(), 120),
        Budget {
            all: 100_000,
            exploration: 100_000,
        },
    );
    let mut source = Spotify::new(world.client());
    let held = world.api.hold();
    for number in 1..=120 {
        assert_eq!(source.get(artist_id(number), None), Err(Error::Timeout));
    }
    until_asked(&world.api, 1);
    let album = |source: &mut Spotify| {
        source.children("spotify:album:madeUpAlbum1".into(), first(50), None)
    };
    assert_eq!(album(&mut source), Err(Error::Timeout));
    held.let_go();
    assert!(settled(|| album(&mut source)).is_ok());
    // The press waited for the one description under way, and for none of those that wait.
    let asked = world.api.asked();
    assert_eq!(asked[0], "/v1/artists/madeUpArtist1");
    assert_eq!(asked[1], "/v1/albums/madeUpAlbum1");
    assert!(
        asked[2].starts_with("/v1/albums/madeUpAlbum1/tracks"),
        "{asked:?}"
    );
    // The descriptions are asked after it, and given.
    assert!(settled(|| source.get(artist_id(2), None)).is_ok());
}

/// Descriptions the node asks for by itself take no more of exploration's ceiling than leaves room for the lists of
/// presses (`LEFT_FOR_PRESSES`); one beyond it is answered as one that has not come, not as a wait the service asked
/// for, and is asked when the count has room again (row D176, 2026-12-07).
#[test]
fn descriptions_leave_room_for_a_press_in_the_count() {
    use jukelet_plugin_spotify::limits::LEFT_FOR_PRESSES;
    let world = World::over(with_artists(service(), 30), TESTED);
    let mut source = world.source();
    let answers: Vec<_> = (1..=30)
        .map(|number| source.get(artist_id(number), None))
        .collect();
    let described = TESTED.exploration - LEFT_FOR_PRESSES;
    assert_eq!(
        answers.iter().filter(|answer| answer.is_ok()).count(),
        described as usize
    );
    assert!(
        (answers.iter()).all(|answer| answer.is_ok() || *answer == Err(Error::Timeout)),
        "{answers:?}"
    );
    assert_eq!(world.api.asked().len(), described as usize);
    // A press is listed at once.
    assert!(!listed(&mut source, "spotify:album:madeUpAlbum1").is_empty());
    // The rest when the window has passed.
    world.later(WINDOW);
    assert!(source.get(artist_id(30), None).is_ok());
}

/// The lookup the plugin makes itself to list what a track holds is asked for the press that opened it, not as a
/// description: it is answered while descriptions fill their part of the count (row D172, 2026-12-08).
#[test]
fn a_lookup_for_a_press_is_not_held_back_with_descriptions() {
    let world = World::over(with_artists(service(), 30), TESTED);
    let mut source = world.source();
    let held = (1..=30)
        .map(|number| source.get(artist_id(number), None))
        .filter(|answer| *answer == Err(Error::Timeout))
        .count();
    assert!(held > 0, "the descriptions fill their part of the count");
    let page = source.children("spotify:track:madeUpTrack11".into(), first(50), None);
    assert_eq!(page.map(|page| page.items.len()), Ok(0));
}

/// What the plugin remembers of an item asked for by itself answers for an hour, and the service is asked again after
/// it (D230: the host asks for an item it shows once a day, and a press meanwhile is answered from memory).
#[test]
fn a_description_is_remembered_for_an_hour() {
    let world = World::over(
        with_artists(service(), 12),
        Budget {
            all: 100_000,
            exploration: 100_000,
        },
    );
    let mut source = world.source();
    let ask_all = |source: &mut Spotify| {
        for number in 1..=12 {
            assert!(source.get(artist_id(number), None).is_ok());
        }
    };
    ask_all(&mut source);
    assert_eq!(world.api.asked().len(), 12);
    world.later(DESCRIBED - 1);
    ask_all(&mut source);
    assert_eq!(world.api.asked().len(), 12, "within the hour");
    world.later(1);
    ask_all(&mut source);
    assert_eq!(world.api.asked().len(), 24, "after it");
}

/// A mark the plugin's own count holds back stays asked, and the worker sends it when the count has room again,
/// without being asked again (row D176, 2026-12-07).
#[test]
fn a_mark_held_back_by_the_count_is_sent_when_there_is_room() {
    let world = World::over(
        service(),
        Budget {
            all: 1,
            exploration: 1,
        },
    );
    world.api.at("/v1/me/library", Route::Changed);
    let mut source = Spotify::new(world.client());
    let mark = |source: &mut Spotify, number: u32| {
        source.set_favourite(format!("spotify:track:madeUpHeld{number}"), true, None)
    };
    assert_eq!(settled(|| mark(&mut source, 1)), Ok(()));
    let sent = world.api.asked().len();
    assert_eq!(mark(&mut source, 2), Err(Error::Timeout));
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(
        world.api.asked().len(),
        sent,
        "nothing is sent while the count is full"
    );
    assert_eq!(source.questions_open(), 1, "the mark is still asked");
    world.later(WINDOW);
    until_asked(&world.api, sent + 1);
    assert_eq!(settled(|| mark(&mut source, 2)), Ok(()));
}

/// The lookup the plugin makes for what is played, the forms of a track, is asked as playback, not as a description:
/// it is answered while descriptions fill their part of the count (row D172, 2026-12-08).
#[test]
fn a_lookup_to_play_is_not_held_back_with_descriptions() {
    let world = World::over(with_artists(service(), 30), TESTED);
    let mut source = world.source();
    let held = (1..=30)
        .map(|number| source.get(artist_id(number), None))
        .filter(|answer| *answer == Err(Error::Timeout))
        .count();
    assert!(held > 0, "the descriptions fill their part of the count");
    assert_eq!(
        source.forms("spotify:track:madeUpTrack11".into(), None),
        Ok(vec![PlayableForm::ServiceUri(ServiceUri {
            service: "spotify".into(),
            uri: "spotify:track:madeUpTrack11".into(),
        })])
    );
}

/// A question the count held back is asked soon after the count has room again, within a quarter of a second as the
/// worker looks again (`LOOK_AGAIN`), not at the next time the host asks: the host hears of the answer only when it
/// asks, and asks every 30 s (row D176, after the review of 2026-12-08).
#[test]
fn a_held_question_is_asked_soon_after_there_is_room() {
    let world = World::over(
        service(),
        Budget {
            all: 1,
            exploration: 1,
        },
    );
    world.api.at("/v1/me/library", Route::Changed);
    let mut source = Spotify::new(world.client());
    let mark = |source: &mut Spotify, number: u32| {
        source.set_favourite(format!("spotify:track:madeUpHeld{number}"), true, None)
    };
    assert_eq!(settled(|| mark(&mut source, 1)), Ok(()));
    let sent = world.api.asked().len();
    assert_eq!(mark(&mut source, 2), Err(Error::Timeout));
    // The worker has looked once and found no room; it rests now.
    std::thread::sleep(std::time::Duration::from_millis(50));
    let room = std::time::Instant::now();
    world.later(WINDOW);
    until_asked(&world.api, sent + 1);
    let took = room.elapsed();
    // A quarter of a second and room to spare for a slow machine; a worker that looked once a second would take
    // most of a second here.
    assert!(took < std::time::Duration::from_millis(700), "{took:?}");
}

/// An item that a question for another asker had described while a description of it waited is not asked again:
/// the description is answered from what was had (row D222, after the review of 2026-12-08).
#[test]
fn an_item_described_while_its_description_waited_is_not_asked_again() {
    let world = World::over(with_artists(service(), 30), TESTED);
    let mut source = Spotify::new(world.client());
    for number in 1..=30 {
        assert_eq!(source.get(artist_id(number), None), Err(Error::Timeout));
    }
    let descriptions = |api: &Host| {
        (api.asked().iter())
            .filter(|path| path.starts_with("/v1/artists/"))
            .count()
    };
    until("the descriptions to fill their part of the count", || {
        (descriptions(&world.api) >= 15).then_some(())
    });
    let track = "spotify:track:madeUpTrack11";
    // Its description waits behind the others for room.
    assert_eq!(source.get(track.into(), None), Err(Error::Timeout));
    // A press asks what the track holds: a lookup of its own, asked at once.
    assert_eq!(
        settled(|| source.children(track.into(), first(50), None)).map(|page| page.items.len()),
        Ok(0)
    );
    world.later(WINDOW);
    until_answered(&source);
    let lookups = (world.api.asked().iter())
        .filter(|path| path.starts_with("/v1/tracks/madeUpTrack11"))
        .count();
    assert_eq!(lookups, 1);
    assert!(source.get(track.into(), None).is_ok());
}
