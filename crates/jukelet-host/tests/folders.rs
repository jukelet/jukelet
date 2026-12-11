//! The folders of the local files source explored on a node (D49, ADR 0032): the tree's roots, a folder with its
//! folders first and its audio files after them, and the files at the top of the media folder in a node of their own.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_domain::id::Slug;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_local_files::LocalFiles;
use std::fs;
use std::path::PathBuf;

/// The simulators, and the local files source over a folder of the test's own.
struct WithFiles(Simulators, PathBuf);

impl Plugins for WithFiles {
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            "local-files" => Ok(Box::new(LocalFiles::new(&self.1))),
            _ => self.0.source(plugin, settings),
        }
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

const DOCUMENT: &str = r#"
schema: 1
sources:
  files: { plugin: local-files }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: home }
screens:
  home:
    name: Home
    placements:
      all: { order: 10, explore: files, label: Wszystko }
"#;

/// A media folder with stories in folders and a lullaby at the top.
/// The folder is named `name`, one of each test's own, as the tests run side by side.
fn media(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    for file in [
        "Bajki/Strażak Sam/01 Wielki pożar.mp3",
        "Bajki/Mól książkowy.mp3",
        "kołysanka.mp3",
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }
    root
}

fn press(node: &mut Node, plugins: &WithFiles, key: u8) {
    let surface = plugins
        .0
        .surface
        .borrow()
        .clone()
        .expect("the deck was made");
    let (row, column) = (key / 3, key % 3);
    surface.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
}

/// The screen the deck shows, its name and its labels.
fn shown(node: &Node) -> (String, String, Vec<String>) {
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
    (shown.screen.to_string(), shown.name, labels)
}

#[test]
fn the_folders_of_the_media_folder_are_explored() {
    let plugins = WithFiles(Simulators::default(), media("explored-media"));
    let config = parse(DOCUMENT, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");

    press(&mut node, &plugins, 0);
    assert_eq!(
        shown(&node),
        (
            "@tree/files".into(),
            "Wszystko".into(),
            vec!["Bajki".into(), "explored-media".into()]
        )
    );
    press(&mut node, &plugins, 1);
    assert_eq!(
        shown(&node),
        (
            "@tree/files/Bajki".into(),
            "Bajki".into(),
            vec!["Strażak Sam".into(), "Mól książkowy".into()]
        )
    );
    press(&mut node, &plugins, 1);
    // A file without tags is named by its file name.
    assert_eq!(shown(&node).2, ["01 Wielki pożar"]);
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// A tree of the household's whose node joins a folder of the files and a folder of the simulated catalogue (D116).
const JOINED: &str = r#"
schema: 1
sources:
  files: { plugin: local-files }
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: home }
screens:
  home:
    name: Home
    placements:
      mix: { order: 10, explore: kids/stories, label: Bajki }
trees:
  kids:
    roots:
      - { key: stories, name: Bajki, from: [files/Bajki, catalogue/sam] }
"#;

#[test]
fn a_node_of_the_household_joins_the_entries_of_two_sources() {
    let plugins = WithFiles(Simulators::default(), media("joined-media"));
    let config = parse(JOINED, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");

    press(&mut node, &plugins, 0);
    assert_eq!(
        shown(&node),
        (
            "@tree/kids/stories".into(),
            "Bajki".into(),
            vec!["Mól książkowy".into(), "Wielki pożar".into()]
        ),
        "the folder's own folders are not the node's"
    );
    assert_eq!(node.take_log(), Vec::<String>::new());

    // A source out of reach is said, and the other's entries are shown.
    press(&mut node, &plugins, 0);
    plugins.0.offline.set(true);
    press(&mut node, &plugins, 0);
    assert_eq!(shown(&node).2, ["Mól książkowy"]);
    assert_eq!(
        node.take_log(),
        [
            "the tree of source 'catalogue' did not list the node 'sam': Unreachable(\"the catalogue does not answer\")"
        ]
    );
}

#[test]
fn a_node_of_the_household_waits_for_a_source_that_answers_later() {
    let plugins = WithFiles(Simulators::default(), media("waited-media"));
    let config = parse(JOINED, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    plugins.0.waiting.set(2);
    press(&mut node, &plugins, 0);
    assert_eq!(
        shown(&node).0,
        "home",
        "the deck stays home while a source is waited for"
    );
    for _ in 0..2 {
        node.advance(std::time::Duration::from_millis(20));
        node.pump();
    }
    assert_eq!(
        shown(&node),
        (
            "@tree/kids/stories".into(),
            "Bajki".into(),
            vec!["Mól książkowy".into(), "Wielki pożar".into()]
        )
    );
    assert_eq!(node.take_log(), Vec::<String>::new());
}
