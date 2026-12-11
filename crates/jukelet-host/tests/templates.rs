//! Rule templates (D37, D131, D146, row B4 of 0.3): a rule names a template and gives its values, and the node runs
//! the rule the template makes; `config show` shows that rule; what is wrong is said where it is written.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_core::Event;
use jukelet_core::Refusal;
use jukelet_core::rules::FeedbackBadge;
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::{Diagnostic, Layer, Layers, parse};
use jukelet_host::node::{Node, READ_CLOCK_EVERY};
use jukelet_host::storage::SqliteStore;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;

struct Noon;

impl Clock for Noon {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: NOON,
            synchronised: true,
        }
    }
}

fn household(rules: &str) -> String {
    format!("{HOUSEHOLD}household: {{ timezone: Europe/Warsaw }}\n{rules}")
}

fn problems(document: &str) -> Vec<String> {
    parse(document, "home.yaml")
        .expect_err("the document is not valid")
        .iter()
        .map(Diagnostic::to_string)
        .collect()
}

#[test]
fn every_built_in_template_makes_a_rule_the_node_reads() {
    let document = household(
        r#"rules:
  sam-a-day:
    scope: { profile: family }
    template: daily-count-limit
    with: { limit: 1, grace: 5m, items: [ { source: catalogue, path: sam } ] }
  night:
    scope: household
    template: quiet-hours
    with: { from: "21:00", until: "06:30", types: [episode] }
  quiet:
    scope: { station: demo }
    template: volume-ceiling-by-time
    with: { from: "20:00", until: "07:00", percent: 25 }
  radio-at-seven:
    scope: { station: demo }
    template: schedule
    with: { at: "07:00", days: [mon, tue, wed, thu, fri], item: { source: catalogue, path: trojka }, catch-up: 10m }
  back-to-family:
    scope: { station: demo }
    template: return-to-default-profile
    with: { at: "21:00", profile: family }
  story-time:
    scope: { profile: family }
    template: daily-time-limit
    with: { minutes: 45, types: [episode] }
  sleep:
    scope: { station: demo }
    template: sleep-timer
    with: { after: 30m }
"#,
    );
    let config = parse(&document, "home.yaml");
    assert!(config.is_ok(), "{:?}", config.err());

    // `config show` shows the rules the templates make.
    let layers = Layers::new().with(Layer::Files, "home.yaml", document.clone());
    let effective = layers.effective().unwrap();
    let rules = &effective.document()["rules"];
    assert_eq!(
        rules["sam-a-day"],
        json!({
            "scope": { "profile": "family" },
            "counter": {
                "name": "sam-a-day",
                "window": "day",
                "counts": { "items": [ { "source": "catalogue", "path": "sam" } ], "automatic-starts": true },
            },
            "grace": "5m",
            "if": { "counter": "sam-a-day", "at-least": 1 },
            "then": [ {
                "restrict": { "play": "deny", "items": [ { "source": "catalogue", "path": "sam" } ] },
                "feedback": { "badge": "limit" },
            } ],
        })
    );
    assert_eq!(
        rules["back-to-family"],
        json!({
            "scope": { "station": "demo" },
            "when": { "time": "21:00" },
            "then": [ { "do": "profile.switch", "with": { "profile": "family" } } ],
        })
    );
    assert_eq!(
        rules["story-time"],
        json!({
            "scope": { "profile": "family" },
            "counter": {
                "name": "story-time",
                "window": "day",
                "counts-time": true,
                "counts": { "types": ["episode"], "automatic-starts": true },
            },
            "if": { "counter": "story-time", "at-least-minutes": 45 },
            "then": [ {
                "restrict": { "play": "deny", "types": ["episode"], "overrun": "5m", "fade": "30s" },
                "feedback": { "badge": "limit" },
            } ],
        })
    );
    assert_eq!(
        rules["sleep"],
        json!({
            "scope": { "station": "demo" },
            "when": { "inactivity": "30m" },
            "then": [ { "do": "playback.stop", "with": { "fade": "30s" } } ],
        })
    );
    // A value of the rule made is shown where the rule is written.
    let origin = effective.origin("rules.sam-a-day.grace").unwrap();
    assert_eq!(origin.layer, Layer::Files);
}

#[test]
fn a_household_writes_its_own_template() {
    let document = household(
        r#"rule-templates:
  no-album:
    parameters:
      badge: { type: key, default: lock }
    rule:
      then:
        - restrict: { play: deny, items: [ { source: catalogue, path: album } ] }
          feedback: { badge: $badge }
rules:
  family-no-album:
    scope: { profile: family }
    template: no-album
"#,
    );
    let config = parse(&document, "home.yaml");
    assert!(config.is_ok(), "{:?}", config.err());
}

#[test]
fn what_is_wrong_is_said_where_it_is_written_and_with_its_template() {
    let document = household(
        r#"rules:
  too-many:
    scope: { profile: family }
    template: daily-count-limit
    with: { limit: 99 }
  to-nobody:
    scope: { station: demo }
    template: return-to-default-profile
    with: { at: "21:00", profile: nobody }
  unknown:
    scope: household
    template: bedtime
  said-badly:
    scope: { profile: family }
    template: quiet-hours
    with: { from: "20:00", until: "07:00", say: "Dobranoc." }
  said-in-german:
    scope: { profile: family }
    template: quiet-hours
    with: { from: "20:00", until: "07:00", say: { de: "Gute Nacht." } }
"#,
    );
    let said = problems(&document);
    assert!(
        said.iter().any(|problem| problem.ends_with(
            "rules.said-badly.with.say: `say` is words by language, as { pl: \"Na dziś to już wszystko.\" }"
        )),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|problem| problem.contains("rules.said-in-german")
                && problem.contains("found 'de'")
                && problem.ends_with("(in the rule the template 'quiet-hours' makes)")),
        "{said:?}"
    );
    assert!(
        said.iter().any(|problem| problem.starts_with("home.yaml:")
            && problem.ends_with("rules.too-many.with.limit: `limit` is from 0 to 50")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|problem| problem
                .contains("rules.unknown.template: there is no template 'bedtime'")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|problem| problem.contains("rules.to-nobody")
                && problem
                    .ends_with("(in the rule the template 'return-to-default-profile' makes)")),
        "{said:?}"
    );
}

#[test]
fn a_template_of_the_household_may_take_the_place_of_a_built_in_one() {
    // The layers merge by key: a household's template of the same name replaces what the release brings, field by
    // field, as any value of a lower layer.
    let document = household(
        r#"rule-templates:
  quiet-hours:
    parameters:
      items: { $remove: true }
      types: { $remove: true }
    rule:
      then:
        - restrict: { play: deny }
          feedback: { badge: lock }
rules:
  night:
    scope: household
    template: quiet-hours
    with: { from: "21:00", until: "06:30" }
"#,
    );
    let layers = Layers::new().with(Layer::Files, "home.yaml", document.clone());
    assert!(layers.config().is_ok(), "{:?}", layers.config().err());
    let effective = layers.effective().unwrap();
    assert_eq!(
        effective.document()["rules"]["night"]["then"],
        json!([ { "restrict": { "play": "deny" }, "feedback": { "badge": "lock" } } ])
    );
    // Its rule does not use `say`, which the release's template has: it need not remove it, and a rule that gives it
    // is told that the template has no such parameter.
    let said = problems(&document.replace(
        r#"with: { from: "21:00", until: "06:30" }"#,
        r#"with: { from: "21:00", until: "06:30", say: { pl: "Dobranoc." } }"#,
    ));
    assert!(
        said.iter()
            .any(|problem| problem.contains("rules.night.with.say")
                && problem.contains("the template has no parameter `say`")),
        "{said:?}"
    );
}

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("templates")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node of the household with the PoC's limit on Strażak Sam: `limit` episodes a day, counted at once.
fn start(test: &str, limit: u32) -> (Node, Simulators) {
    let document = household(&format!(
        r#"rules:
  sam-a-day:
    scope: {{ profile: family }}
    template: daily-count-limit
    with: {{ limit: {limit}, grace: 0s, items: [ {{ source: catalogue, path: sam/1 }} ] }}
"#
    ));
    let config = parse(&document, "home.yaml").unwrap();
    let folder = folder(test);
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let plugins = Simulators::default();
    let mut node =
        Node::start_keeping(&folder, store, &config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    (node, plugins)
}

/// Presses the episode's key and lets the output play it; what the node said.
fn play_sam(node: &mut Node, plugins: &Simulators) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let output = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    node.advance(READ_CLOCK_EVERY);
    node.take_events()
}

fn limited(events: &[Event]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            Event::PlayRefused { reason: Refusal::Restricted { rule, feedback }, .. }
                if rule.to_string() == "sam-a-day" && feedback.badge == FeedbackBadge::Limit
        )
    })
}

#[test]
fn the_daily_count_limit_closes_the_items_once_it_is_reached() {
    let (mut node, plugins) = start("count", 1);
    assert!(!limited(&play_sam(&mut node, &plugins)));
    assert!(limited(&play_sam(&mut node, &plugins)));
}

#[test]
fn a_daily_count_limit_of_zero_closes_the_items_at_once() {
    let (mut node, plugins) = start("zero", 0);
    assert!(limited(&play_sam(&mut node, &plugins)));
}

/// The PoC's story limit, as V-8 asks it of 0.3's exit criterion (row G3): the built-in template, not a rule written
/// for the test, with its default grace period. A story heard for less than the grace period, as a mistaken press is,
/// does not count; one heard for longer does, and then the category is closed: its key and its stories show 🌙 and a
/// press on either is refused and hears the household's words, while what is outside the category still plays. As in
/// the PoC, whose message was a sound file made beforehand, the words are a recording of the configuration (row D4).
#[test]
fn the_pocs_story_limit_is_the_daily_count_limit_template() {
    let document = household(
        r#"rules:
  stories-a-day:
    scope: { profile: family }
    template: daily-count-limit
    with:
      limit: 1
      items: [ { source: catalogue, path: sam } ]
      say: { pl: "To już wszystkie bajki na dziś." }
speech:
  recorded:
    - { language: pl, text: "To już wszystkie bajki na dziś.", file: limit.wav }
"#,
    )
    .replacen(
        "album: { order: 30, item: { source: catalogue, path: album } }",
        "category: { order: 30, item: { source: catalogue, path: sam } }",
        1,
    )
    .replacen(
        "household: { timezone: Europe/Warsaw }",
        "household: { timezone: Europe/Warsaw, language: pl }",
        1,
    )
    .replacen(
        "browser: { plugin: simulated-output }",
        "browser: { plugin: simulated-output, settings: { local-files: true, plays: [wav, mp3, aac] } }",
        1,
    );
    assert!(
        document.contains("category:")
            && document.contains("language: pl")
            && document.contains("local-files"),
        "the fixture no longer has what the test replaces"
    );
    let config = parse(&document, "home.yaml").unwrap();
    let folder = folder("story-limit");
    std::fs::write(folder.join("limit.wav"), b"RIFF\0\0\0\0WAVE").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let plugins = Simulators::default();
    let mut node =
        Node::start_keeping(&folder, store, &config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    let surface = plugins.surface.borrow().clone().unwrap();
    let output = plugins.output.borrow().clone().unwrap();
    // Presses a key of the first row and lets the output start what it asked for; what the node said.
    let press = |node: &mut Node, column: u8, heard: Duration| {
        surface.borrow_mut().press("deck", 0, column).unwrap();
        node.pump();
        for _ in 0..2 {
            output.borrow_mut().tick();
            node.pump();
        }
        node.advance(heard);
        node.take_events()
    };
    let refused = |events: &[Event]| {
        events.iter().any(|event| {
            matches!(
                event,
                Event::PlayRefused { reason: Refusal::Restricted { rule, feedback }, .. }
                    if rule.to_string() == "stories-a-day" && feedback.badge == FeedbackBadge::Limit
            )
        })
    };
    let counted = |events: &[Event]| {
        (events.iter()).any(|event| matches!(event, Event::Counted { counter, count: 1, .. } if counter.to_string() == "stories-a-day"))
    };
    let moons = |node: &Node| -> Vec<String> {
        let shown = node
            .screen(
                &Caller::local(),
                &Screen {
                    surface: "deck".parse().unwrap(),
                },
            )
            .unwrap();
        (shown.keys.into_iter())
            .filter(|key| key.text.contains("limit reached"))
            .map(|key| key.label)
            .collect()
    };
    const SAM: u8 = 0;
    const RADIO: u8 = 1;
    const CATEGORY: u8 = 2;

    // A story pressed by mistake and left after 30 s, within the 60 s of grace, does not count.
    let mistake = press(&mut node, SAM, Duration::from_secs(30));
    assert!(!refused(&mistake) && !counted(&mistake), "{mistake:?}");
    let radio = press(&mut node, RADIO, Duration::from_secs(5));
    assert!(!counted(&radio), "{radio:?}");
    assert!(moons(&node).is_empty());

    // The story played again and heard past the grace period counts, and closes the category.
    let story = press(&mut node, SAM, Duration::from_secs(61));
    assert!(!refused(&story) && counted(&story), "{story:?}");
    assert_eq!(moons(&node), ["Wielki pożar", "Strażak Sam"]);

    // Neither the story nor its category is let in, and each refused press hears the household's words; the radio,
    // outside the category, still plays.
    for key in [SAM, CATEGORY] {
        let mut events = press(&mut node, key, Duration::ZERO);
        assert!(refused(&events), "{events:?}");
        for _ in 0..5 {
            if (events.iter()).any(|event| matches!(event, Event::Announcing { .. })) {
                break;
            }
            output.borrow_mut().tick();
            node.pump();
            events.extend(node.take_events());
        }
        assert!(
            (events.iter()).any(|event| matches!(event, Event::Announcing { .. })),
            "{events:?}"
        );
        let said = output.borrow().taken("tab").cloned();
        let said = said.expect("the output was handed the words");
        assert_eq!(said.title, "To już wszystkie bajki na dziś.");
        // Heard to their end, and the story is back before the next press.
        for _ in 0..2 {
            output.borrow_mut().tick();
            node.pump();
        }
        output.borrow_mut().finish("tab").unwrap();
        node.pump();
        node.take_events();
    }
    assert!(!refused(&press(&mut node, RADIO, Duration::ZERO)));
    assert_eq!(moons(&node), ["Wielki pożar", "Strażak Sam"]);
}
