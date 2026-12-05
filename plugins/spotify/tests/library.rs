//! The library and the items of the source against a stand-in for the Web API on this machine.
//!
//! The answers here are written by hand from the service's reference pages (read on 2026-12-05), with the fields
//! those pages name and made-up identifiers, names and addresses. They are not recorded from the service, and no
//! test reaches it.

mod common;

use common::{ACCOUNT, Host, Route, Shared, exchange};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{
    Artwork, ContentPolicy, Error, Item, ItemKind, ItemNumber, ItemPage, Page, PlayableForm,
    ServiceUri,
};
use jukelet_plugin_spotify::Spotify;
use jukelet_plugin_spotify::client::Client;
use jukelet_plugin_spotify::library::REMEMBERED;
use jukelet_plugin_spotify::limits::{Budget, Limits, WINDOW};
use jukelet_plugin_spotify::sign_in::{App, Hosts, REDIRECT};
use jukelet_plugin_spotify::tokens::{Kept, TokenStore};
use serde_json::{Value, json as object};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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
            with(track(14), "disc_number", 2.into()),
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
    api.at("/v1/playlists/madeUpList2/items", refusal(403));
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
}

impl World {
    fn over(api: Host, budget: Budget) -> Self {
        let world = World {
            api,
            now: Arc::new(AtomicU64::new(START)),
            limits: Limits::with(budget),
            store: Shared::default(),
        };
        let kept = Kept {
            access: "made-up-access".into(),
            access_until: START + 100 * REMEMBERED,
            refresh: "made-up-refresh".into(),
            signed_in: START,
            scope: "user-library-read".into(),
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
        let now = self.now.clone();
        Client::new(
            App {
                client_id: "0123456789abcdef0123456789abcdef".into(),
                redirect: REDIRECT.into(),
            },
            Hosts {
                // No test here needs the token endpoint: the access token holds throughout.
                accounts: self.api.url.clone(),
                api: self.api.url.clone(),
            },
            ACCOUNT,
            exchange(),
            Arc::new(move || now.load(Ordering::SeqCst)),
            Box::new(self.store.clone()),
            self.limits.clone(),
        )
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
    let page = source.children(id.into(), first(50)).unwrap();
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

const NO_OVERLAP: ContentPolicy = ContentPolicy { no_overlap: true };

#[test]
fn the_source_passes_the_source_suite_and_the_tree_suite() {
    let world = World::new();
    let mut source = world.source();
    jukelet_sdk::source::check(&mut source, "spotify:track:made-up");
    jukelet_sdk::tree::check(&mut source, "library/else");
    // A well-formed identifier the service does not have is one the source does not have either.
    for id in ["spotify:track:madeUpNowhere", "spotify:album:madeUpNowhere"] {
        assert_eq!(source.get(id.into()), Err(Error::NotFound), "{id}");
        assert_eq!(
            source.children(id.into(), first(10)),
            Err(Error::NotFound),
            "{id}"
        );
        assert_eq!(source.forms(id.into()), Err(Error::NotFound), "{id}");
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
    let roots = Source::roots(&mut source).unwrap();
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
    let roots = Source::roots(&mut source).unwrap();
    assert_eq!(roots.len(), 5);
    assert!(!titles(&roots).contains(&"Audiobooks"));
    assert_eq!(
        source.get("library/audiobooks".into()),
        Err(Error::NotFound)
    );
    assert_eq!(
        source.children("library/audiobooks".into(), first(10)),
        Err(Error::NotFound)
    );
    let tree = source.tree().expect("the library is a tree");
    assert_eq!(tree.roots().unwrap().len(), 5);
    assert_eq!(
        tree.entries("library/audiobooks".into(), first(10)),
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
            policy: NO_OVERLAP,
            ancestors: Vec::new(),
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
            // A track has its album's picture and is inside its album.
            artwork: cover("album1"),
            playable: true,
            has_children: false,
            kind: Some(ItemKind::Track),
            number: Some(ItemNumber {
                disc: Some(1),
                track: 1
            }),
            released: None,
            policy: NO_OVERLAP,
            ancestors: vec!["spotify:album:madeUpAlbum1".into()],
        }
    );
    assert_eq!(
        tracks
            .iter()
            .map(|track| track.playable)
            .collect::<Vec<_>>(),
        [true, false, false, true]
    );
    assert_eq!(
        tracks[3].number,
        Some(ItemNumber {
            disc: Some(2),
            track: 4
        })
    );
    // What plays is played by the service's URI; what does not has no form.
    assert_eq!(
        source.forms("spotify:track:madeUpTrack11".into()),
        Ok(vec![PlayableForm::ServiceUri(ServiceUri {
            service: "spotify".into(),
            uri: "spotify:track:madeUpTrack11".into(),
        })])
    );
    assert_eq!(
        source.forms("spotify:track:madeUpTrack12".into()),
        Ok(vec![])
    );
    assert_eq!(
        source.forms("spotify:album:madeUpAlbum1".into()),
        Ok(vec![])
    );

    // A track is described the same when it is asked for by itself, from another shape of the service's answer.
    let mut alone = world.source();
    assert_eq!(
        alone.get("spotify:track:madeUpTrack11".into()).as_ref(),
        Ok(&tracks[0])
    );
    let mut liked = world.source();
    assert_eq!(listed(&mut liked, "library/tracks")[0], tracks[0]);
}

#[test]
fn a_playlist_opens_only_where_the_service_gives_its_entries() {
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
            policy: NO_OVERLAP,
            ancestors: Vec::new(),
        }
    );
    // Someone else's playlist that the account only follows cannot be opened; one it collaborates on can.
    assert_eq!(
        (playlists.iter().map(|list| list.has_children)).collect::<Vec<_>>(),
        [true, false, true]
    );
    // Who the account is was asked once, for all three.
    let asked = world.api.asked();
    assert_eq!(asked.iter().filter(|path| *path == "/v1/me").count(), 1);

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
        .children("spotify:playlist:madeUpList1".into(), first(4))
        .unwrap();
    assert_eq!(titles(&page.items), ["Made-up Track 11"]);
    assert_eq!(page.next.as_deref(), Some("4"));

    // A later page asked for when the pages before it are no longer remembered: the entries before it are asked
    // for first, so that a track the playlist holds twice is still given once, where it is first.
    world.later(REMEMBERED);
    let asked = world.api.asked().len();
    let later = Page {
        cursor: Some("1".into()),
        limit: 50,
    };
    let page = source
        .children("spotify:playlist:madeUpList1".into(), later)
        .unwrap();
    assert_eq!(
        titles(&page.items),
        ["Made-up Episode 1", "Made-up Track 21"]
    );
    assert_eq!(page.next, None);
    assert_eq!(
        world.api.asked()[asked..],
        [
            "/v1/playlists/madeUpList1/items?additional_types=track,episode&limit=1&offset=0",
            "/v1/playlists/madeUpList1/items?additional_types=track,episode&limit=50&offset=1",
        ]
    );

    // A refusal of the entries is a playlist without a list, not a failure.
    assert_eq!(
        source.children("spotify:playlist:madeUpList2".into(), first(50)),
        Ok(ItemPage {
            items: Vec::new(),
            next: None
        })
    );
    // The same playlist asked for by itself is described as the list described it.
    let mut alone = world.source();
    assert_eq!(
        alone.get("spotify:playlist:madeUpList1".into()).as_ref(),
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
            policy: NO_OVERLAP,
            ancestors: vec!["spotify:show:madeUpShow1".into()],
        }
    );
    assert!(!episodes[1].playable);
    // An episode without a picture of its own has its show's.
    assert_eq!(episodes[2].artwork, cover("show1"));
    let mut alone = world.source();
    assert_eq!(
        alone.get("spotify:episode:madeUpEpisode1".into()).as_ref(),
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
            policy: NO_OVERLAP,
            ancestors: vec!["spotify:audiobook:madeUpBook1".into()],
        }
    );
    // Asked for by itself, a chapter is not among the service's episodes and is asked for as a chapter.
    let mut alone = world.source();
    assert_eq!(
        alone.get("spotify:episode:madeUpChapter1".into()).as_ref(),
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
        .children("library/albums".into(), first(500))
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
        .children("spotify:artist:madeUpArtist1".into(), first(50))
        .unwrap();
    assert_eq!(page.items.len(), 10);
    assert_eq!(page.next.as_deref(), Some("10"));
    assert_eq!(
        world.api.asked().last().unwrap(),
        "/v1/artists/madeUpArtist1/albums?include_groups=album,single,compilation&limit=10&offset=0"
    );

    // The artists the account follows are paged by the last artist of the page before.
    let page = source.children("library/artists".into(), first(2)).unwrap();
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
        assert_eq!(source.children(id.into(), page), Err(Error::NotFound));
    }
    assert_eq!(world.api.asked().len(), asked);
    // A page of nothing asks nothing.
    assert_eq!(
        source.children("library/albums".into(), first(0)),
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
        assert_eq!(source.get(track.external.clone()).as_ref(), Ok(track));
        source.forms(track.external.clone()).unwrap();
    }
    assert_eq!(listed(&mut source, "spotify:album:madeUpAlbum1"), tracks);
    assert_eq!(world.api.asked().len(), 2);

    // Later they are asked for again, so that what is shown is what the service has.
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
            .get("spotify:track:madeUpTrack11".into())
            .unwrap()
            .title,
        "Made-up Track, renamed"
    );

    // After a sign-in, which may be of another account, nothing that was said before is given.
    source.forget_answers();
    listed(&mut source, "spotify:album:madeUpAlbum1");
    assert_eq!(world.api.asked().len(), 5);
}

#[test]
fn the_service_is_asked_on_a_thread_of_the_sources_own() {
    let world = World::new();
    let mut source = Spotify::new(world.client());
    let mut answers = Vec::new();
    let began = std::time::Instant::now();
    let page = loop {
        match source.children("library/albums".into(), first(50)) {
            Ok(page) => break page,
            // Not come yet: the host asks again.
            Err(Error::Timeout) => {
                answers.push(Error::Timeout);
                assert!(began.elapsed() < std::time::Duration::from_secs(20));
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
        source.children("library/albums".into(), first(50)),
        Err(Error::AuthorisationNeeded)
    );
    assert_eq!(
        source.get("spotify:album:madeUpAlbum1".into()),
        Err(Error::AuthorisationNeeded)
    );
    assert!(world.api.seen().is_empty());
    // The shelves are there all the same, so that a tile has something to say it on.
    assert_eq!(Source::roots(&mut source).unwrap().len(), 6);

    // A failure is said once to who asks, and the question is then asked again. A wait the service asks for
    // holds for what is asked next.
    let world = World::new();
    world.api.at("/v1/me/albums", refusal(503));
    let mut source = world.source();
    assert_eq!(
        source.children("library/albums".into(), first(50)),
        Err(Error::Unreachable("the service answered 503".into()))
    );
    world.api.at("/v1/me/albums", refusal(429));
    assert_eq!(
        source.children("library/albums".into(), first(50)),
        Err(Error::RateLimited(60))
    );
    let asked = world.api.asked().len();
    assert_eq!(
        source.children("library/shows".into(), first(50)),
        Err(Error::RateLimited(60))
    );
    assert_eq!(world.api.asked().len(), asked, "nothing is asked in a wait");
    world.later(60);
    world.api.at("/v1/me/albums", refusal(403));
    assert_eq!(
        source.children("library/albums".into(), first(50)),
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
    // The fourth is not, and says for how long.
    let window = u32::try_from(WINDOW).unwrap();
    assert_eq!(
        source.children("library/shows".into(), first(50)),
        Err(Error::RateLimited(window))
    );
    assert_eq!(world.api.asked().len(), 3);
    // What is remembered is still given.
    assert_eq!(listed(&mut source, "library/albums").len(), 2);
    // When the window has passed the shelf is listed.
    world.later(WINDOW);
    assert_eq!(listed(&mut source, "library/shows").len(), 1);
}
