//! The podcast source (F-SRC-8): the feeds of the configuration, read through a fetch the test gives.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{Artwork, Encoding, Error, HttpStream, Item, Page, PlayableForm};
use jukelet_plugin_podcasts::{Feed, Fetch, Podcasts};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const STORIES: &str = "https://feeds.test/stories.xml";
const NEWS: &str = "https://feeds.test/news.xml";

/// A feed of four episodes, written out of order, and two that are left out: one without a file and one that
/// repeats the guid of another.
const STORIES_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title> Bedtime Stories </title>
    <itunes:image href="https://feeds.test/stories.jpg"/>
    <item>
      <title>The Fox</title>
      <guid isPermaLink="false">story-2</guid>
      <pubDate>Tue, 24 Nov 2026 19:00:00 +0100</pubDate>
      <itunes:duration>12:30</itunes:duration>
      <enclosure url="https://media.test/fox.mp3" length="1" type="audio/mpeg"/>
    </item>
    <item>
      <title>The Owl</title>
      <guid>story-3</guid>
      <pubDate>Mon, 30 Nov 2026 19:00:00 +0100</pubDate>
      <itunes:duration>1:02:03</itunes:duration>
      <itunes:image href="https://feeds.test/owl.jpg"/>
      <enclosure url="https://media.test/owl.m4a" length="1" type="audio/x-m4a"/>
    </item>
    <item>
      <title>A note without sound</title>
      <guid>note</guid>
      <pubDate>Tue, 01 Dec 2026 08:00:00 +0100</pubDate>
    </item>
    <item>
      <title><![CDATA[The Bear & the Bee]]></title>
      <pubDate>Fri, 20 Nov 2026 19:00:00 +0100</pubDate>
      <enclosure url="http://media.test/bear.ogg?from=feed" length="1"/>
    </item>
    <item>
      <title>The Fox, again</title>
      <guid>story-2</guid>
      <pubDate>Wed, 25 Nov 2026 19:00:00 +0100</pubDate>
      <enclosure url="https://media.test/fox-again.mp3" type="audio/mpeg"/>
    </item>
    <item>
      <title>Undated</title>
      <guid>undated</guid>
      <enclosure url="https://media.test/undated.mp3" type="audio/mpeg"/>
    </item>
  </channel>
</rss>"#;

const NEWS_FEED: &str = r#"<rss version="2.0"><channel><title>Morning News</title>
<image><url>https://feeds.test/news.png</url></image>
<item><title>Today</title><guid>today</guid><pubDate>2026-11-30T06:00:00Z</pubDate>
<enclosure url="https://media.test/today.aac" type="audio/aac"/></item></channel></rss>"#;

/// Feeds that answer from a table the test can change, and the addresses they were asked for.
#[derive(Clone, Default)]
struct Feeds {
    bodies: Arc<Mutex<HashMap<String, Result<String, String>>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Feeds {
    fn with(feeds: &[(&str, &str)]) -> Self {
        let this = Self::default();
        for (url, body) in feeds {
            this.answer(url, Ok(body));
        }
        this
    }

    fn answer(&self, url: &str, body: Result<&str, &str>) {
        let body = body.map(str::to_owned).map_err(str::to_owned);
        self.bodies.lock().unwrap().insert(url.into(), body);
    }

    fn fetch(&self) -> Fetch {
        let this = self.clone();
        Arc::new(move |url: &str| {
            this.asked.lock().unwrap().push(url.into());
            let body = this.bodies.lock().unwrap().get(url).cloned();
            body.unwrap_or(Err(format!("{url}: 404")))
                .map(String::into_bytes)
        })
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn feed(key: &str, url: &str, name: Option<&str>) -> Feed {
    Feed {
        key: key.into(),
        url: url.into(),
        name: name.map(Into::into),
    }
}

fn configured() -> Vec<Feed> {
    vec![
        feed("stories", STORIES, None),
        feed("news", NEWS, Some("News")),
    ]
}

const HOUR: Duration = Duration::from_secs(3600);

fn source(feeds: &Feeds, every: Duration) -> Podcasts {
    Podcasts::answering_at_once(configured(), feeds.fetch(), every)
}

fn all(source: &mut Podcasts, id: &str) -> Vec<Item> {
    source
        .children(
            id.into(),
            Page {
                cursor: None,
                limit: 100,
            },
            None,
        )
        .unwrap()
        .items
}

#[test]
fn the_podcast_source_passes_the_source_suite() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED), (NEWS, NEWS_FEED)]);
    jukelet_sdk::source::check(&mut source(&feeds, HOUR), "episode/stories/nothing");
    jukelet_sdk::source::check(&mut source(&feeds, Duration::ZERO), "feed/elsewhere");
    jukelet_sdk::source::check(
        &mut Podcasts::answering_at_once(Vec::new(), feeds.fetch(), HOUR),
        "feed/stories",
    );
}

#[test]
fn a_feed_is_named_as_configured_or_as_it_names_itself() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED), (NEWS, NEWS_FEED)]);
    let roots = source(&feeds, HOUR).roots(None).unwrap();
    let described: Vec<_> = (roots.iter())
        .map(|item| {
            (
                item.external.as_str(),
                item.title.as_str(),
                item.artwork.clone(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            (
                "feed/stories",
                "Bedtime Stories",
                Some(Artwork::Url("https://feeds.test/stories.jpg".into()))
            ),
            (
                "feed/news",
                "News",
                Some(Artwork::Url("https://feeds.test/news.png".into()))
            ),
        ]
    );
    assert!(roots.iter().all(|item| item.has_children && !item.playable));
}

#[test]
fn episodes_come_newest_first_with_their_day_length_picture_and_file() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED)]);
    let mut source = source(&feeds, HOUR);
    let episodes = all(&mut source, "feed/stories");
    let described: Vec<_> = (episodes.iter())
        .map(|item| {
            (
                item.external.as_str(),
                item.title.as_str(),
                item.subtitle.as_deref(),
                item.duration_ms,
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            (
                "episode/stories/story-3",
                "The Owl",
                Some("2026-11-30"),
                Some(3_723_000)
            ),
            (
                "episode/stories/story-2",
                "The Fox",
                Some("2026-11-24"),
                Some(750_000)
            ),
            // Without a guid, the episode is known by the address of its file.
            (
                "episode/stories/http://media.test/bear.ogg?from=feed",
                "The Bear & the Bee",
                Some("2026-11-20"),
                None
            ),
            // Without a date, last.
            ("episode/stories/undated", "Undated", None, None),
        ]
    );
    // Every episode is inside its feed (contract 0.8).
    assert!(
        (episodes.iter()).all(|episode| episode.ancestors == ["feed/stories"]),
        "{episodes:?}"
    );
    assert!(
        episodes
            .iter()
            .all(|item| item.playable && !item.has_children)
    );
    // The moment of release, in seconds since 1970 in UTC, for a series to order by (F-PRG-8).
    let released: Vec<_> = episodes.iter().map(|item| item.released).collect();
    assert_eq!(
        released,
        [Some(1796061600), Some(1795543200), Some(1795197600), None]
    );
    assert!(episodes.iter().all(|item| item.number.is_none()));
    // An episode's own picture, else the feed's.
    assert_eq!(
        episodes[0].artwork,
        Some(Artwork::Url("https://feeds.test/owl.jpg".into()))
    );
    assert_eq!(
        episodes[1].artwork,
        Some(Artwork::Url("https://feeds.test/stories.jpg".into()))
    );

    let form = |source: &mut Podcasts, id: &str| source.forms(id.into(), None).unwrap();
    let stream = |url: &str, container: Option<&str>, codec: Option<&str>| {
        vec![PlayableForm::HttpStream(HttpStream {
            url: url.into(),
            encoding: Encoding {
                container: container.map(Into::into),
                codec: codec.map(Into::into),
            },
            live: false,
        })]
    };
    assert_eq!(
        form(&mut source, "episode/stories/story-3"),
        stream("https://media.test/owl.m4a", Some("mp4"), None)
    );
    assert_eq!(
        form(&mut source, "episode/stories/story-2"),
        stream("https://media.test/fox.mp3", Some("mp3"), Some("mp3"))
    );
    // Without a type, by the end of the address.
    assert_eq!(
        form(
            &mut source,
            "episode/stories/http://media.test/bear.ogg?from=feed"
        ),
        stream("http://media.test/bear.ogg?from=feed", Some("ogg"), None)
    );
    assert_eq!(form(&mut source, "feed/stories"), []);
    assert_eq!(
        source.get("episode/stories/note".into(), None),
        Err(Error::NotFound)
    );
}

#[test]
fn episodes_come_in_pages() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED)]);
    let mut source = source(&feeds, HOUR);
    let mut ids = Vec::new();
    let mut cursor = None;
    loop {
        let page = source
            .children("feed/stories".into(), Page { cursor, limit: 3 }, None)
            .unwrap();
        ids.extend(page.items.into_iter().map(|item| item.external));
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    let every: Vec<String> = (all(&mut source, "feed/stories").into_iter())
        .map(|item| item.external)
        .collect();
    assert_eq!(ids, every);
}

#[test]
fn a_feed_is_read_again_only_after_its_interval_and_a_failure_keeps_what_was_read() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED)]);
    let mut once = source(&feeds, HOUR);
    all(&mut once, "feed/stories");
    all(&mut once, "feed/stories");
    once.get("episode/stories/story-3".into(), None).unwrap();
    assert_eq!(feeds.asked(), [STORIES]);

    let feeds = Feeds::with(&[(STORIES, STORIES_FEED)]);
    let mut always = source(&feeds, Duration::ZERO);
    assert_eq!(all(&mut always, "feed/stories").len(), 4);
    // A newer feed is read on the next question.
    feeds.answer(
        STORIES,
        Ok(NEWS_FEED.replace("Morning News", "Stories").as_str()),
    );
    let titles: Vec<String> = (all(&mut always, "feed/stories").into_iter())
        .map(|item| item.title)
        .collect();
    assert_eq!(titles, ["Today"]);
    // A feed that fails, or is not a feed any more, leaves the episodes read before.
    feeds.answer(STORIES, Err("timed out"));
    assert_eq!(all(&mut always, "feed/stories").len(), 1);
    feeds.answer(STORIES, Ok("<html>a captive portal</html>"));
    assert_eq!(all(&mut always, "feed/stories").len(), 1);
    assert_eq!(feeds.asked().len(), 4);
}

#[test]
fn a_feed_that_cannot_be_read_says_why() {
    let feeds = Feeds::with(&[
        (STORIES, "<rss><channel><title>Broken"),
        (NEWS, "<feed xmlns=\"http://www.w3.org/2005/Atom\"/>"),
    ]);
    let mut source = source(&feeds, HOUR);
    let unreachable = |result: Result<Vec<Item>, Error>| match result {
        Err(Error::Unreachable(reason)) => reason,
        other => panic!("{other:?}"),
    };
    let page = Page {
        cursor: None,
        limit: 10,
    };
    let reason = unreachable(
        source
            .children("feed/stories".into(), page.clone(), None)
            .map(|page| page.items),
    );
    assert!(reason.contains("not XML"), "{reason}");
    let reason = unreachable(
        source
            .children("feed/news".into(), page.clone(), None)
            .map(|page| page.items),
    );
    assert!(reason.contains("not RSS"), "{reason}");
    // Its root is still listed, under its key or its name.
    let titles: Vec<String> = (source.roots(None).unwrap().into_iter())
        .map(|item| item.title)
        .collect();
    assert_eq!(titles, ["stories", "News"]);

    // A document type is refused: its entities could make a small file large.
    let feeds = Feeds::with(&[(
        STORIES,
        "<!DOCTYPE rss [<!ENTITY a \"aaaa\">]><rss><channel><title>&a;</title></channel></rss>",
    )]);
    let reason = unreachable(
        Podcasts::answering_at_once(configured(), feeds.fetch(), HOUR)
            .children("feed/stories".into(), page, None)
            .map(|page| page.items),
    );
    assert!(reason.contains("not XML"), "{reason}");
}

#[test]
fn a_feed_is_read_on_a_thread_of_its_own() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED)]);
    let mut source = Podcasts::new(configured(), feeds.fetch(), HOUR);
    let page = Page {
        cursor: None,
        limit: 10,
    };
    // Asked now, answered later: the host asks again in a moment.
    let first = source.children("feed/stories".into(), page.clone(), None);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut answer = first;
    while answer == Err(Error::Timeout) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        answer = source.children("feed/stories".into(), page.clone(), None);
    }
    assert_eq!(answer.unwrap().items.len(), 4);
}

#[test]
fn feeds_are_checked_as_configured() {
    assert_eq!(feed("stories", STORIES, Some("Stories")).check(), Ok(()));
    for wrong in [
        feed("Stories", STORIES, None),
        feed("stories", "feeds.test/stories.xml", None),
        feed("stories", "ftp://feeds.test/stories.xml", None),
        feed("stories", STORIES, Some(" ")),
    ] {
        assert!(wrong.check().is_err(), "{wrong:?}");
    }
}

/// Found by the review of G3: a feed that has never been read is not asked again on every question, its failure is
/// said, a feed read again between two pages neither repeats nor skips an episode, a feed in another encoding is
/// read, and a space in the name of a file does not lose the episode.
#[test]
fn a_feed_that_fails_is_not_asked_on_every_question_and_says_why() {
    let feeds = Feeds::default();
    let mut failing = source(&feeds, HOUR);
    for _ in 0..5 {
        let roots = failing.roots(None).unwrap();
        assert_eq!(
            roots[0].subtitle.as_deref(),
            Some("Not read: https://feeds.test/stories.xml: 404")
        );
        assert_eq!(
            failing.get("episode/stories/story-3".into(), None),
            Err(Error::Unreachable(
                "https://feeds.test/stories.xml: 404".into()
            ))
        );
    }
    // Once each, until the retry is due.
    assert_eq!(feeds.asked(), [STORIES, NEWS]);

    // Read before and failing now: the episodes stay, and the feed says why it was not read again.
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED)]);
    let mut source = source(&feeds, Duration::ZERO);
    all(&mut source, "feed/stories");
    feeds.answer(STORIES, Err("timed out"));
    assert_eq!(all(&mut source, "feed/stories").len(), 4);
    let roots = source.roots(None).unwrap();
    assert_eq!(roots[0].subtitle.as_deref(), Some("Not read: timed out"));
    feeds.answer(STORIES, Ok(STORIES_FEED));
    assert_eq!(source.roots(None).unwrap()[0].subtitle, None);
}

#[test]
fn a_feed_read_again_between_two_pages_continues_where_the_first_ended() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED)]);
    let mut source = source(&feeds, Duration::ZERO);
    let first = source
        .children(
            "feed/stories".into(),
            Page {
                cursor: None,
                limit: 2,
            },
            None,
        )
        .unwrap();
    // A new episode comes out at the top of the feed.
    let newer = STORIES_FEED.replace(
        "    <item>\n      <title>The Fox</title>",
        "    <item><title>The Cat</title><guid>story-4</guid><pubDate>Thu, 03 Dec 2026 19:00:00 +0100</pubDate>\
         <enclosure url=\"https://media.test/cat.mp3\" type=\"audio/mpeg\"/></item>\n    <item>\n      <title>The Fox</title>",
    );
    feeds.answer(STORIES, Ok(&newer));
    let second = source
        .children(
            "feed/stories".into(),
            Page {
                cursor: first.next,
                limit: 2,
            },
            None,
        )
        .unwrap();
    let ids: Vec<String> = (first.items.into_iter().chain(second.items))
        .map(|item| item.external)
        .collect();
    assert_eq!(
        ids,
        [
            "episode/stories/story-3",
            "episode/stories/story-2",
            "episode/stories/http://media.test/bear.ogg?from=feed",
            "episode/stories/undated",
        ]
    );
}

#[test]
fn a_feed_in_another_encoding_is_read_and_a_space_in_a_file_name_is_kept() {
    let mut body = b"<?xml version=\"1.0\" encoding=\"windows-1250\"?><rss version=\"2.0\"><channel><title>Bajki z \
                     \xA3odzi</title><item><title>Ma\xB3y miecz</title><guid>1</guid>\
                     <enclosure url=\"https://media.test/Ma ly miecz.mp3\" type=\"audio/mpeg\"/></item>\
                     </channel></rss>"
        .to_vec();
    body.shrink_to_fit();
    let fetch: Fetch = Arc::new(move |_: &str| Ok(body.clone()));
    let mut source = Podcasts::answering_at_once(vec![feed("bajki", STORIES, None)], fetch, HOUR);
    assert_eq!(source.roots(None).unwrap()[0].title, "Bajki z Łodzi");
    let episodes = all(&mut source, "feed/bajki");
    assert_eq!(episodes[0].title, "Mały miecz");
    assert_eq!(
        source.forms("episode/bajki/1".into(), None).unwrap(),
        [PlayableForm::HttpStream(HttpStream {
            url: "https://media.test/Ma%20ly%20miecz.mp3".into(),
            encoding: Encoding {
                container: Some("mp3".into()),
                codec: Some("mp3".into()),
            },
            live: false,
        })]
    );
}

/// Found by the second review of G3: a feed that keeps only its newest episodes drops one as a new one comes out, and
/// a page that ended on the one dropped continues where it would have, neither repeating nor skipping one.
#[test]
fn a_page_whose_last_episode_left_the_feed_continues_from_where_it_was() {
    let feed = |guids: &[&str]| {
        let items: String = guids.iter()
            .map(|guid| {
                format!(
                    "<item><title>{guid}</title><guid>{guid}</guid><pubDate>{} Nov 2026 19:00 GMT</pubDate>\
                     <enclosure url=\"https://media.test/{guid}.mp3\" type=\"audio/mpeg\"/></item>",
                    // Each episode keeps its day: a is the oldest, e the newest.
                    20 + u32::from(guid.as_bytes()[0] - b'a')
                )
            })
            .collect();
        format!("<rss version=\"2.0\"><channel><title>Stories</title>{items}</channel></rss>")
    };
    let feeds = Feeds::with(&[(STORIES, &feed(&["d", "c", "b", "a"]))]);
    let mut source = source(&feeds, Duration::ZERO);
    let first = source
        .children(
            "feed/stories".into(),
            Page {
                cursor: None,
                limit: 2,
            },
            None,
        )
        .unwrap();
    // A new episode comes out, and c, the last of the first page, leaves the feed.
    feeds.answer(STORIES, Ok(&feed(&["e", "d", "b", "a"])));
    let second = source
        .children(
            "feed/stories".into(),
            Page {
                cursor: first.next,
                limit: 2,
            },
            None,
        )
        .unwrap();
    let ids: Vec<String> = (first.items.into_iter().chain(second.items))
        .map(|item| item.external)
        .collect();
    assert_eq!(
        ids,
        [
            "episode/stories/d",
            "episode/stories/c",
            "episode/stories/b",
            "episode/stories/a"
        ]
    );
    assert_eq!(second.next, None);

    // Found by the third review: c leaves and nothing comes; b is not skipped.
    feeds.answer(STORIES, Ok(&feed(&["d", "c", "b", "a"])));
    let first = source
        .children(
            "feed/stories".into(),
            Page {
                cursor: None,
                limit: 2,
            },
            None,
        )
        .unwrap();
    feeds.answer(STORIES, Ok(&feed(&["d", "b", "a"])));
    let second = source
        .children(
            "feed/stories".into(),
            Page {
                cursor: first.next,
                limit: 2,
            },
            None,
        )
        .unwrap();
    let ids: Vec<String> = second.items.into_iter().map(|item| item.external).collect();
    assert_eq!(ids, ["episode/stories/b", "episode/stories/a"]);
}

#[test]
fn the_podcast_tree_passes_the_tree_suite() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED), (NEWS, NEWS_FEED)]);
    jukelet_sdk::tree::check(&mut source(&feeds, HOUR), "feed/elsewhere");
    jukelet_sdk::tree::check(
        &mut Podcasts::answering_at_once(Vec::new(), feeds.fetch(), HOUR),
        "feed/stories",
    );
}

#[test]
fn a_feed_is_a_node_of_the_tree_with_its_episodes() {
    let feeds = Feeds::with(&[(STORIES, STORIES_FEED), (NEWS, NEWS_FEED)]);
    let mut source = source(&feeds, HOUR);
    let episodes: Vec<String> = all(&mut source, "feed/stories")
        .into_iter()
        .map(|item| item.external)
        .collect();
    let tree = source.tree().expect("the podcasts offer a tree");
    let roots: Vec<(String, String)> =
        (jukelet_plugin_api::tree_provider::TreeProvider::roots(tree, None).unwrap())
            .into_iter()
            .map(|node| (node.key, node.name))
            .collect();
    assert_eq!(
        roots,
        [
            ("feed/stories".to_owned(), "Bedtime Stories".to_owned()),
            ("feed/news".to_owned(), "News".to_owned())
        ]
    );
    let page = || Page {
        cursor: None,
        limit: 100,
    };
    let entries: Vec<String> = (tree
        .entries("feed/stories".into(), page(), None)
        .unwrap()
        .items)
        .into_iter()
        .map(|item| item.external)
        .collect();
    assert_eq!(entries, episodes);
    assert!(
        tree.child_nodes("feed/stories".into(), page(), None)
            .unwrap()
            .nodes
            .is_empty()
    );
    assert_eq!(
        tree.entries(episodes[0].clone(), page(), None).unwrap_err(),
        Error::NotFound,
        "an episode is no node"
    );
}
