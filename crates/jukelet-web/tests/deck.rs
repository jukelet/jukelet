//! The browser's node on the native target, with a household and a catalogue as a page gives them: its panel of 15
//! keys, a tree of folders opened down to a tune, the next tune handed over when the page's player says the first
//! ended, and a radio station.

use jukelet_web::WebNode;
use serde_json::Value;

const HOUSEHOLD: &str = r#"
schema: 1
sources:
  library: { plugin: demo-library }
  radio: { plugin: radio }
outputs:
  demo: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 96 } }
    output: demo/browser
    default-profile: everyone
profiles:
  everyone: { name: Everyone, home: home }
household: { layout-template: deck }
templates:
  deck:
    slots:
      back: { anchor: bottom-left, action: nav.back }
      toggle: { anchor: "row -1, column 3", action: playback.play-pause }
      now: { anchor: bottom-right, widget: now-playing }
screens:
  home:
    name: Home
    slots: { back: false }
    placements:
      music: { order: 10, item: { source: library, path: music } }
      station: { order: 20, item: { source: radio, path: station/example } }
"#;

const CATALOGUE: &str = r#"{
  "library": [
    { "id": "music", "title": "Music", "icon": "🎵", "entries": [
      { "id": "music/classical", "title": "Classical", "icon": "🎻", "entries": [
        { "id": "music/classical/baroque", "title": "Baroque", "entries": [
          { "id": "music/classical/baroque/minuet", "title": "Minuet in G", "file": "tunes/minuet.wav",
            "melody": "D5 G4", "voice": "harpsichord" },
          { "id": "music/classical/baroque/canon", "title": "Canon in D", "file": "https://cdn.example/canon.mp3" }
        ] }
      ] }
    ] }
  ],
  "stations": [ { "key": "example", "name": "Example FM", "url": "https://radio.example/live.mp3", "icon": "📻" } ]
}"#;

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("the node answers JSON")
}

fn labels(node: &mut WebNode) -> Vec<String> {
    let answer = json(&node.query("surface.screen", "surface=deck"));
    assert_eq!(answer["status"], 200, "{answer}");
    let keys = answer["body"]["keys"].as_array().expect("keys").clone();
    keys.iter()
        .map(|key| key["label"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn press(node: &mut WebNode, key: usize) {
    let body = format!(r#"{{"surface":"deck","key":{key}}}"#);
    let answer = json(&node.command("surface.press", &body));
    assert_eq!(answer["status"], 200, "{answer}");
}

/// Lets the simulated device report what it was asked, as the page's timer does.
fn settle(node: &mut WebNode) {
    for _ in 0..4 {
        node.tick(50.0);
    }
}

fn started() -> WebNode {
    WebNode::new("https://example.test/demo/", HOUSEHOLD, CATALOGUE).expect("the node starts")
}

#[test]
fn the_tree_opens_to_a_tune_and_the_next_follows_it() {
    let mut node = started();
    assert_eq!(&labels(&mut node)[..2], ["Music", "Example FM"]);
    assert!(node.log().is_empty());

    press(&mut node, 0);
    assert_eq!(labels(&mut node)[0], "Classical");
    press(&mut node, 0);
    assert_eq!(labels(&mut node)[0], "Baroque");
    press(&mut node, 0);
    assert_eq!(&labels(&mut node)[..2], ["Minuet in G", "Canon in D"]);

    press(&mut node, 0);
    settle(&mut node);
    let handed = json(&node.device());
    assert_eq!(
        handed["url"], "https://example.test/demo/tunes/minuet.wav",
        "{handed}"
    );
    assert_eq!(handed["playing"], true);

    // The player says how long the tune is and that it ended: the folder's queue goes on, to a file at an address of
    // its own.
    node.played(14_000.0, Some(14_400.0));
    node.ended();
    settle(&mut node);
    let next = json(&node.device());
    assert_eq!(next["url"], "https://cdn.example/canon.mp3", "{next}");
    assert!(node.log().is_empty());
}

#[test]
fn a_station_plays_its_stream() {
    let mut node = started();
    press(&mut node, 1);
    settle(&mut node);
    let handed = json(&node.device());
    assert_eq!(handed["url"], "https://radio.example/live.mp3", "{handed}");
}

#[test]
fn a_catalogue_that_is_not_one_is_said() {
    let refused = WebNode::new("https://example.test/", HOUSEHOLD, "{ \"library\": 3 }").err();
    assert!(refused.is_some_and(|said| said.starts_with("the catalogue:")));
}
