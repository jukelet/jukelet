//! A podcast of the podcasts source reaches the list of its episodes as a podcast (F-SRC-8, F-BEH-2): the behaviours
//! written for the item type `podcast` apply to it, and an episode plays from the list.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_core::Event;
use jukelet_domain::id::{ItemId, Slug};
use jukelet_domain::screen::ScreenId;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_podcasts::{EVERY, Feed, Podcasts};
use std::sync::Arc;

const FEED: &str = "https://feeds.test/stories.xml";

/// Two episodes, the newest first in the source's order: "The Owl", then "The Fox".
const STORIES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0">
  <channel>
    <title>Bedtime Stories</title>
    <item>
      <title>The Fox</title>
      <guid>fox</guid>
      <pubDate>Tue, 24 Nov 2026 19:00:00 +0100</pubDate>
      <enclosure url="https://media.test/fox.mp3" length="1" type="audio/mpeg"/>
    </item>
    <item>
      <title>The Owl</title>
      <guid>owl</guid>
      <pubDate>Mon, 30 Nov 2026 19:00:00 +0100</pubDate>
      <enclosure url="https://media.test/owl.mp3" length="1" type="audio/mpeg"/>
    </item>
  </channel>
</rss>"#;

/// The simulators, and the podcasts source over the feed above.
struct WithPodcasts(Simulators);

impl Plugins for WithPodcasts {
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        if plugin.as_str() != "podcasts" {
            return self.0.source(plugin, settings);
        }
        let feeds = vec![Feed {
            key: "stories".into(),
            url: FEED.into(),
            name: None,
        }];
        let fetch = Arc::new(|url: &str| match url {
            FEED => Ok(STORIES.as_bytes().to_vec()),
            _ => Err(format!("nothing at {url}")),
        });
        Ok(Box::new(Podcasts::answering_at_once(feeds, fetch, EVERY)))
    }

    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        self.0.output(plugin, settings, host)
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        self.0.surface(plugin, settings, host)
    }
}

/// A screen with the podcast; `behaviours` is the household's.
fn document(behaviours: &str) -> String {
    format!(
        r#"
schema: 1
sources:
  pods: {{ plugin: podcasts }}
outputs:
  browser: {{ plugin: simulated-output, settings: {{ plays: [mp3] }} }}
stations:
  demo:
    surfaces:
      - {{ plugin: virtual-surface, settings: {{ rows: 2, columns: 3, size: 72 }} }}
    output: browser/tab
    default-profile: family
profiles:
  family: {{ name: Rodzina, home: stories }}
screens:
  stories:
    name: Stories
    placements:
      bedtime: {{ order: 10, item: {{ source: pods, path: feed/stories }} }}
{behaviours}"#
    )
}

fn start(behaviours: &str) -> (Node, WithPodcasts) {
    let plugins = WithPodcasts(Simulators::default());
    let config = parse(&document(behaviours), "home.yaml").expect("the document is valid");
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    (node, plugins)
}

fn press(node: &mut Node, plugins: &WithPodcasts, key: u8) -> Vec<Event> {
    let surface = plugins
        .0
        .surface
        .borrow()
        .clone()
        .expect("the deck was made");
    surface.borrow_mut().press("deck", 0, key).unwrap();
    node.pump();
    node.take_events()
}

fn episode(guid: &str) -> ItemId {
    ItemId::derive(
        &"podcasts".parse().unwrap(),
        &format!("episode/stories/{guid}"),
    )
}

/// The screen the deck shows and its labels.
fn shown(node: &Node) -> (ScreenId, String, Vec<String>) {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .expect("the deck shows a screen");
    let labels = (shown.keys.iter())
        .map(|key| key.label.clone())
        .filter(|label| !label.is_empty())
        .collect();
    (shown.screen, shown.name, labels)
}

#[test]
fn a_podcast_lists_its_episodes_newest_first_and_an_episode_plays() {
    let (mut node, plugins) = start("");
    press(&mut node, &plugins, 0);
    let podcast = ItemId::derive(&"podcasts".parse().unwrap(), "feed/stories");
    let (screen, name, labels) = shown(&node);
    assert_eq!(screen, ScreenId::Children(podcast));
    assert_eq!(name, "Bedtime Stories");
    assert_eq!(labels, ["The Owl", "The Fox"]);
    let events = press(&mut node, &plugins, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { item, .. }] if *item == episode("owl")),
        "{events:?}"
    );
}

#[test]
fn behaviours_written_for_podcasts_apply_to_a_podcast_of_the_source() {
    // Only an item that its source says is a podcast is sorted so.
    let (mut node, plugins) = start("behaviours:\n  podcast:\n    core.sort: title\n");
    press(&mut node, &plugins, 0);
    assert_eq!(shown(&node).2, ["The Fox", "The Owl"]);
}

#[test]
fn a_collection_of_the_latest_episodes_is_listed_from_the_source_and_plays() {
    // The collection is set to play: its latest episode, the only one it takes, starts at the press (F-COL-1, D74).
    let collection = "collections:
  newest:
    name: Newest
    smart: { latest-children-of: { source: pods, path: feed/stories }, limit: 1 }
    behaviours: { core.on-enter: play }
";
    let text = document(collection).replace(
        "      bedtime:",
        "      newest: { order: 20, collection: newest }\n      bedtime:",
    );
    let plugins = WithPodcasts(Simulators::default());
    let config = parse(&text, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert_eq!(shown(&node).2, ["Bedtime Stories", "Newest"]);
    node.take_events();
    let events = press(&mut node, &plugins, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { item, .. }] if *item == episode("owl")),
        "{events:?}"
    );
}
