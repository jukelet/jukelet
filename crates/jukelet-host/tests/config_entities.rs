//! The commands that change a profile, an item, a collection or a rule one thing at a time (F-MCP-3, F-RULE-1): each
//! is made into the edits of `config.change`, checked as a whole and written as one step that `config.undo` takes
//! back; with `dry-run` it says what it would change, refused as the call itself would be, and changes nothing. A
//! profile the caller may not be told of is answered as one there is not.

mod common;

use common::*;
use jukelet_api::config::{Edited, Undo};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_host::caller::{Caller, Role};
use jukelet_host::config::Layers;
use jukelet_host::config::editor::Editor;
use jukelet_host::node::Node;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// A household with a private profile, Dad's, that the member below may not be told of, a static collection and a
/// smart one, and a rule made from a template.
const WRITTEN: &str = r#"# The family's jukebox.
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts: { family: {} }
    default-account: family
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, leo]
profiles:
  family: { name: Rodzina, home: music }
  dad: { name: Dad, home: music, visibility: private }
  leo:
    name: Leo
    home: music
    screens: [music, grid]
screens:
  music:
    name: Music
    placements:
      tune: { order: 10, item: { source: streaming, path: tune }, label: Tune }
      zebra: { order: 20, item: { source: streaming, path: library/news }, label: Zebra }
      box: { order: 30, collection: tales, label: Tales }
    behaviours:
      profiles:
        leo: { core.next: none }
  grid:
    name: Grid
    placements:
      one: { order: 10, label: One, action: say.time }
  spare:
    name: Spare
    placements:
      two: { order: 10, label: Two, action: say.time }
collections:
  tales:
    name: Tales
    static:
      - { source: streaming, path: tune }
      - { source: streaming, path: library/news }
  loose:
    name: Loose
    static: [ { source: streaming, path: tune } ]
  newest:
    name: Newest
    smart: { latest-children-of: { source: streaming, path: library }, limit: 3 }
rules:
  bedtime:
    scope: { profile: leo }
    template: sleep-timer
    with: { after: 20m }
  dads:
    scope: { profile: dad }
    template: sleep-timer
  by-hand:
    scope: household
    then:
      - restrict: { volume.max: 60 }
"#;

fn key<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    text.parse().unwrap()
}

fn start(name: &str) -> (Node, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("config-entities")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), WRITTEN).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_events();
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    (node, folder)
}

fn home(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("home.yaml")).unwrap()
}

/// A member permitted the household's profiles but Dad's, who may edit screens and rules and manage public profiles.
fn member() -> Caller {
    Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap()
}

/// Calls the command `name` with `arguments` by its name, as the API and an integration call it.
fn command(
    node: &mut Node,
    caller: &Caller,
    name: &str,
    arguments: Value,
) -> Result<Edited, Error> {
    node.operate(
        caller,
        jukelet_api::Kind::Command,
        name,
        &arguments.to_string(),
    )
    .map(|answer| serde_json::from_value(answer).unwrap())
}

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn with_dry_run(arguments: &Value) -> Value {
    let mut arguments = arguments.clone();
    arguments["dry-run"] = json!(true);
    arguments
}

/// Makes the command, first with `dry-run`, which answers the same edits and changes nothing; then checks that
/// `config.undo` takes the step back.
fn made_and_undone(node: &mut Node, folder: &Path, name: &str, arguments: Value) -> Edited {
    let before = home(folder);
    let local = Caller::local();
    let previewed = command(node, &local, name, with_dry_run(&arguments)).unwrap();
    assert!(!previewed.made, "{name}: {previewed:?}");
    assert_eq!(home(folder), before, "{name}");
    let made = command(node, &local, name, arguments).unwrap();
    assert!(made.made, "{name}: {made:?}");
    assert_eq!(made.edits, previewed.edits, "{name}");
    assert_eq!(made.key, previewed.key, "{name}");
    assert_ne!(home(folder), before, "{name}");
    let undone = node.config_undo(&local, &Undo { session: None }).unwrap();
    assert_eq!(Some(undone), made.step.clone(), "{name}");
    assert_eq!(home(folder), before, "{name}: undone");
    made
}

/// A refusal of the call and of its dry run alike, nothing written.
fn refused(node: &mut Node, folder: &Path, caller: &Caller, name: &str, arguments: Value) -> Error {
    let before = home(folder);
    let previewed = command(node, caller, name, with_dry_run(&arguments)).unwrap_err();
    let made = command(node, caller, name, arguments).unwrap_err();
    assert_eq!(
        (previewed.kind, &previewed.reason, &previewed.message),
        (made.kind, &made.reason, &made.message),
        "{name}"
    );
    assert_eq!(home(folder), before, "{name}");
    made
}

#[test]
fn a_profile_is_made_changed_given_screens_and_removed() {
    let (mut node, folder) = start("profile-life");
    let made = made_and_undone(
        &mut node,
        &folder,
        "profile.create",
        json!({ "name": "Tales Time", "home": "grid", "screens": ["music"], "volume-max": 40 }),
    );
    assert_eq!(made.key, "tales-time");
    let made = command(
        &mut node,
        &Caller::local(),
        "profile.create",
        json!({ "profile": "ola", "name": "Ola", "home": "grid", "screens": ["music"] }),
    )
    .unwrap();
    assert_eq!(made.key, "ola");
    // The home screen is among the profile's, first.
    assert!(
        home(&folder).contains(r#"screens: ["grid","music"]"#),
        "{}",
        home(&folder)
    );

    for (name, arguments) in [
        (
            "profile.update",
            json!({ "profile": "ola", "name": "Ola B", "history": false, "return": { "after-inactivity": "30m" } }),
        ),
        (
            "profile.attach-screen",
            json!({ "profile": "ola", "screen": "spare" }),
        ),
        (
            "profile.set-home",
            json!({ "profile": "ola", "screen": "music" }),
        ),
        (
            "profile.detach-screen",
            json!({ "profile": "ola", "screen": "music" }),
        ),
        ("profile.remove", json!({ "profile": "ola" })),
    ] {
        made_and_undone(&mut node, &folder, name, arguments);
    }

    // What changes nothing is answered so, and makes no step.
    let local = Caller::local();
    let same = command(
        &mut node,
        &local,
        "profile.set-home",
        json!({ "profile": "ola", "screen": "grid" }),
    )
    .unwrap();
    assert!(same.edits.is_empty() && same.step.is_none(), "{same:?}");
    let same = command(
        &mut node,
        &local,
        "profile.attach-screen",
        json!({ "profile": "family", "screen": "spare" }),
    )
    .unwrap();
    assert!(same.edits.is_empty(), "{same:?}");

    for (name, arguments, reason) in [
        (
            "profile.detach-screen",
            json!({ "profile": "ola", "screen": "grid" }),
            "screen-in-use",
        ),
        (
            "profile.detach-screen",
            json!({ "profile": "family", "screen": "grid" }),
            "screens-list-needed",
        ),
        (
            "profile.set-home",
            json!({ "profile": "ola", "screen": "spare" }),
            "screen-not-attached",
        ),
        (
            "profile.create",
            json!({ "profile": "ola", "name": "Ola", "home": "grid" }),
            "key-taken",
        ),
        (
            "profile.create",
            json!({ "name": "Nobody", "home": "nowhere" }),
            "no-such-screen",
        ),
        (
            "profile.update",
            json!({ "profile": "ola", "language": "pl", "unset": ["language"] }),
            "malformed",
        ),
    ] {
        let error = refused(&mut node, &folder, &local, name, arguments);
        assert_eq!(error.reason.as_deref(), Some(reason), "{name}: {error:?}");
    }
}

#[test]
fn a_profile_others_name_is_kept_and_its_own_values_go_with_it() {
    let (mut node, folder) = start("profile-in-use");
    let local = Caller::local();
    // A station takes the family as its default.
    let error = refused(
        &mut node,
        &folder,
        &local,
        "profile.remove",
        json!({ "profile": "family" }),
    );
    assert_eq!(error.reason.as_deref(), Some("profile-in-use"));
    assert!(error.message.contains("the station 'demo'"), "{error:?}");
    // Leo, a station's too, and a rule's scope.
    let error = refused(
        &mut node,
        &folder,
        &local,
        "profile.remove",
        json!({ "profile": "leo" }),
    );
    assert_eq!(error.reason.as_deref(), Some("profile-in-use"));

    // Dad's is named nowhere but by his own entry; Leo's values on a screen go with Leo where nothing else names him.
    let written = home(&folder)
        .replace(
            "    selectable-profiles: [family, leo]\n",
            "    selectable-profiles: [family]\n",
        )
        .replace("    scope: { profile: leo }\n", "    scope: household\n");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let (mut node, folder) = {
        let config = Layers::read(&folder).unwrap().config().unwrap();
        let plugins = Simulators::default();
        let mut node = Node::start(&config, &plugins, None).unwrap();
        let mut editor = Editor::new(&folder);
        editor.start(true).unwrap();
        node.set_configuration(Box::new(Kept { editor, plugins }));
        (node, folder)
    };
    let made = made_and_undone(
        &mut node,
        &folder,
        "profile.remove",
        json!({ "profile": "leo" }),
    );
    let paths: Vec<Vec<String>> = (made.edits.iter())
        .map(|edit| serde_json::to_value(edit).unwrap())
        .map(|edit| read(edit.as_object().unwrap().values().next().unwrap()["path"].clone()))
        .collect();
    assert!(
        paths.contains(&["profiles", "leo"].map(String::from).to_vec()),
        "{paths:?}"
    );
    assert!(
        paths.contains(
            &["screens", "music", "behaviours", "profiles", "leo"]
                .map(String::from)
                .to_vec()
        ),
        "{paths:?}"
    );
}

/// A member who may not be told of Dad's profile is answered of it exactly as of a profile there is not, by every
/// command that names a profile, with `dry-run` or without, and a key Dad's profile has is refused for a new profile
/// as a key any profile has.
#[test]
fn a_hidden_profile_is_answered_as_one_there_is_not() {
    let (mut node, folder) = start("hidden-profile");
    let member = member();
    let calls = |profile: &str| {
        vec![
            ("profile.update", json!({ "profile": profile, "name": "X" })),
            (
                "profile.update",
                json!({ "profile": profile, "volume-max": 10 }),
            ),
            ("profile.remove", json!({ "profile": profile })),
            (
                "profile.attach-screen",
                json!({ "profile": profile, "screen": "spare" }),
            ),
            (
                "profile.detach-screen",
                json!({ "profile": profile, "screen": "grid" }),
            ),
            (
                "profile.set-home",
                json!({ "profile": profile, "screen": "grid" }),
            ),
            (
                "item.update",
                json!({ "item": "itm_01hq3v8k2m9x7c4t6b5n0d1f2g", "profile": profile, "label": "X" }),
            ),
            (
                "rule.add",
                json!({ "template": "sleep-timer", "scope": { "profile": profile } }),
            ),
            (
                "rule.update",
                json!({ "rule": "bedtime", "scope": { "profile": profile } }),
            ),
            (
                "rule.add",
                json!({ "template": "return-to-default-profile", "scope": "household",
                        "with": { "at": "19:00", "profile": profile } }),
            ),
        ]
    };
    for ((name, hidden), (_, unknown)) in calls("dad").into_iter().zip(calls("ghost")) {
        let hidden = refused(&mut node, &folder, &member, name, hidden);
        let unknown = refused(&mut node, &folder, &member, name, unknown);
        assert_eq!(
            (
                hidden.kind,
                hidden.reason.clone(),
                hidden.message.replace("dad", "<p>")
            ),
            (
                unknown.kind,
                unknown.reason.clone(),
                unknown.message.replace("ghost", "<p>")
            ),
            "{name}"
        );
        assert_eq!(
            hidden.reason.as_deref(),
            Some("no-such-profile"),
            "{name}: {hidden:?}"
        );
    }
    // A rule whose scope is Dad's is the rule it is: its scope, which names him, is not the member's to change or take
    // away, with a dry run as without.
    for (name, arguments) in [
        ("rule.remove", json!({ "rule": "dads" })),
        (
            "rule.update",
            json!({ "rule": "dads", "scope": "household" }),
        ),
    ] {
        let error = refused(&mut node, &folder, &member, name, arguments);
        assert_eq!(
            error.reason.as_deref(),
            Some("withheld"),
            "{name}: {error:?}"
        );
        assert!(!names(&error.message, "dad"), "{name}: {error:?}");
    }
    // A key that is taken is taken alike, whoever has it.
    let taken = |node: &mut Node, profile: &str| {
        let error = refused(
            node,
            &folder,
            &member,
            "profile.create",
            json!({ "profile": profile, "name": "X", "home": "music" }),
        );
        (
            error.kind,
            error.reason,
            error.message.replace(profile, "<p>"),
        )
    };
    let dad = taken(&mut node, "dad");
    assert_eq!(dad, taken(&mut node, "leo"));
    assert_eq!(dad.1.as_deref(), Some("key-taken"));
    // A profile made from a name that is a hidden key is given another key, which names it not.
    let made = command(
        &mut node,
        &member,
        "profile.create",
        json!({ "name": "Dad", "home": "music", "dry-run": true }),
    );
    // A member's profile waits for no one in a dry run; the key is not Dad's.
    let made = made.unwrap();
    // The key made from the name passes over the keys any profile has, as one given is refused for them: that some
    // profile has `dad` is what a member may learn from it (D670).
    assert_eq!(made.key, "dad-2", "{made:?}");
}

#[test]
fn a_token_s_change_of_a_profile_or_a_rule_waits_and_its_dry_run_does_not() {
    let (mut node, folder) = start("profile-token");
    use jukelet_api::token::Scope;
    let token = member()
        .with_token(
            "assistant",
            &jukelet_host::caller::Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    for (name, arguments) in [
        (
            "profile.update",
            json!({ "profile": "leo", "name": "Leon" }),
        ),
        ("profile.create", json!({ "name": "Ola", "home": "music" })),
        (
            "rule.update",
            json!({ "rule": "bedtime", "with": { "after": "30m" } }),
        ),
    ] {
        let waits = command(&mut node, &token, name, arguments.clone()).unwrap_err();
        assert_eq!(waits.kind, ErrorKind::Permission, "{name}: {waits:?}");
        assert_eq!(
            waits.reason.as_deref(),
            Some("confirmation-needed"),
            "{name}: {waits:?}"
        );
        let previewed = command(&mut node, &token, name, with_dry_run(&arguments)).unwrap();
        assert!(!previewed.made, "{name}");
    }
    // A collection is the household's screens': made at once.
    let made = command(
        &mut node,
        &token,
        "collection.create",
        json!({ "name": "Songs", "items": [{ "source": "streaming", "path": "tune" }] }),
    )
    .unwrap();
    assert!(made.made);
    assert_ne!(home(&folder), WRITTEN);
}

#[test]
fn a_static_collection_is_made_filled_ordered_and_removed() {
    let (mut node, folder) = start("collections");
    let made = made_and_undone(
        &mut node,
        &folder,
        "collection.create",
        json!({ "name": "Night Songs", "items": [{ "source": "streaming", "path": "tune" }] }),
    );
    assert_eq!(made.key, "night-songs");
    for (name, arguments) in [
        (
            "collection.add",
            json!({ "collection": "tales", "item": { "source": "streaming", "path": "library/news" }, "position": 1 }),
        ),
        (
            "collection.add",
            json!({ "collection": "tales", "item": { "source": "streaming", "path": "tune" } }),
        ),
        (
            "collection.remove-item",
            json!({ "collection": "tales", "position": 2 }),
        ),
        (
            "collection.move-item",
            json!({ "collection": "tales", "from": 2, "to": 1 }),
        ),
        ("collection.remove", json!({ "collection": "loose" })),
    ] {
        made_and_undone(&mut node, &folder, name, arguments);
    }
    let local = Caller::local();
    for (name, arguments, reason) in [
        (
            "collection.remove-item",
            json!({ "collection": "tales", "position": 3 }),
            "no-such-position",
        ),
        (
            "collection.move-item",
            json!({ "collection": "tales", "from": 0, "to": 1 }),
            "no-such-position",
        ),
        (
            "collection.add",
            json!({ "collection": "newest", "item": { "source": "streaming", "path": "tune" } }),
            "not-static",
        ),
        (
            "collection.remove",
            json!({ "collection": "tales" }),
            "collection-in-use",
        ),
        (
            "collection.remove",
            json!({ "collection": "nothing" }),
            "no-such-collection",
        ),
        (
            "collection.create",
            json!({ "collection": "tales", "name": "Again", "items": [{ "source": "streaming", "path": "tune" }] }),
            "key-taken",
        ),
        (
            "collection.create",
            json!({ "name": "Empty", "items": [] }),
            "no-items",
        ),
        (
            "collection.remove-item",
            json!({ "collection": "loose", "position": 1 }),
            "last-item",
        ),
    ] {
        let error = refused(&mut node, &folder, &local, name, arguments);
        assert_eq!(error.reason.as_deref(), Some(reason), "{name}: {error:?}");
    }
    let error = refused(
        &mut node,
        &folder,
        &local,
        "collection.remove",
        json!({ "collection": "tales" }),
    );
    assert!(
        error
            .message
            .contains("the tile 'box' of the screen 'music'"),
        "{error:?}"
    );
}

#[test]
fn a_rule_from_a_template_is_added_changed_and_removed() {
    let (mut node, folder) = start("rules");
    let made = made_and_undone(
        &mut node,
        &folder,
        "rule.add",
        json!({ "template": "daily-count-limit", "scope": { "profile": "leo" }, "with": { "limit": 3 } }),
    );
    assert_eq!(made.key, "daily-count-limit");
    for (name, arguments) in [
        (
            "rule.update",
            json!({ "rule": "bedtime", "with": { "after": "30m" } }),
        ),
        (
            "rule.update",
            json!({ "rule": "bedtime", "scope": "household" }),
        ),
        (
            "rule.update",
            json!({ "rule": "bedtime", "unset": ["after"] }),
        ),
        ("rule.remove", json!({ "rule": "bedtime" })),
    ] {
        made_and_undone(&mut node, &folder, name, arguments);
    }
    let local = Caller::local();
    for (name, arguments, reason) in [
        (
            "rule.update",
            json!({ "rule": "by-hand", "scope": "household" }),
            "not-from-a-template",
        ),
        (
            "rule.remove",
            json!({ "rule": "by-hand" }),
            "not-from-a-template",
        ),
        ("rule.remove", json!({ "rule": "nothing" }), "no-such-rule"),
        (
            "rule.add",
            json!({ "rule": "bedtime", "template": "sleep-timer", "scope": "household" }),
            "key-taken",
        ),
        (
            "rule.add",
            json!({ "template": "sleep-timer", "scope": "household", "mode": "nothing" }),
            "no-such-mode",
        ),
        (
            "rule.add",
            json!({ "template": "daily-count-limit", "scope": "household", "with": { "limit": "many" } }),
            "invalid-configuration",
        ),
    ] {
        let error = refused(&mut node, &folder, &local, name, arguments);
        assert_eq!(error.reason.as_deref(), Some(reason), "{name}: {error:?}");
    }
}

#[test]
fn a_mode_s_own_rule_is_added_from_a_template() {
    let (mut node, folder) = start("mode-rules");
    let written = home(&folder).replace(
        "rules:\n  bedtime:",
        "modes:\n  quiet:\n    name: Quiet\nrules:\n  bedtime:",
    );
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node2 = Node::start(&config, &plugins, None).unwrap();
    let mut editor = Editor::new(&folder);
    editor.start(true).unwrap();
    node2.set_configuration(Box::new(Kept { editor, plugins }));
    drop(std::mem::replace(&mut node, node2));
    let made = made_and_undone(
        &mut node,
        &folder,
        "rule.add",
        json!({ "template": "volume-ceiling-by-time", "scope": "household", "mode": "quiet",
                "with": { "from": "19:00", "until": "07:00", "percent": 30 } }),
    );
    let path = serde_json::to_value(&made.edits[0]).unwrap();
    assert_eq!(
        path["set"]["path"],
        json!(["modes", "quiet", "rules", "volume-ceiling-by-time"]),
        "{path}"
    );
}

#[test]
fn an_item_is_named_and_hidden_and_an_unknown_one_is_refused() {
    let (mut node, folder) = start("items");
    let local = Caller::local();
    let error = refused(
        &mut node,
        &folder,
        &local,
        "item.update",
        json!({ "item": "itm_01hq3v8k2m9x7c4t6b5n0d1f2g", "label": "X" }),
    );
    assert_eq!(error.reason.as_deref(), Some("unknown-item"), "{error:?}");
    // An item the household has values of already is one to change.
    let written = home(&folder).replace(
        "collections:\n",
        "items:\n  itm_01hq3v8k2m9x7c4t6b5n0d1f2g: { core.label: Old }\ncollections:\n",
    );
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let mut editor = Editor::new(&folder);
    editor.start(true).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    for arguments in [
        json!({ "item": "itm_01hq3v8k2m9x7c4t6b5n0d1f2g", "label": "New", "hidden": true }),
        json!({ "item": "itm_01hq3v8k2m9x7c4t6b5n0d1f2g", "profile": "leo", "label": "Leo's" }),
        json!({ "item": "itm_01hq3v8k2m9x7c4t6b5n0d1f2g", "unset": ["label"] }),
    ] {
        made_and_undone(&mut node, &folder, "item.update", arguments);
    }
}

/// The household's own profile, which the core makes where the documents write none, is a profile the node runs: a new
/// profile is not given its key, asked for or made from the name, nor any word the configuration takes for a profile's
/// key, and the refusal is the one of any key in use.
#[test]
fn a_key_the_node_runs_is_not_given_to_a_new_profile() {
    let (mut node, folder) = start("household-key");
    assert!(!WRITTEN.contains("  household:"));
    let local = Caller::local();
    let in_use = refused(
        &mut node,
        &folder,
        &local,
        "profile.create",
        json!({ "profile": "leo", "name": "X", "home": "music" }),
    );
    for key in ["household", "active", "profile", "private", "private-2"] {
        let error = refused(
            &mut node,
            &folder,
            &member(),
            "profile.create",
            json!({ "profile": key, "name": "X", "home": "music" }),
        );
        assert_eq!(
            error.reason.as_deref(),
            Some("key-taken"),
            "{key}: {error:?}"
        );
        assert_eq!(
            error.message.replace(&format!("'{key}'"), "<p>"),
            in_use.message.replace("'leo'", "<p>"),
            "{key}"
        );
    }
    let made = command(
        &mut node,
        &local,
        "profile.create",
        json!({ "name": "Household", "home": "music", "dry-run": true }),
    )
    .unwrap();
    assert_eq!(made.key, "household-2", "{made:?}");
    // A name whose key would stand for a private profile's is given one of its own kind.
    for name in ["Private", "Private 7"] {
        let made = command(
            &mut node,
            &local,
            "profile.create",
            json!({ "name": name, "home": "music", "dry-run": true }),
        )
        .unwrap();
        assert_eq!(made.key, "profile-2", "{name}: {made:?}");
    }
}

/// A condition counts with a counter by its name, which only a rule of the household's keeps: a rule is in use where
/// another counts with the counter it keeps, and a mode's rule, which keeps none, is in use by no condition, though a
/// counter of another rule bears its key.
#[test]
fn a_rule_is_in_use_only_by_a_condition_on_its_own_counter() {
    let (_, folder) = start("counter-uses");
    let written = home(&folder).replace(
        "rules:\n  bedtime:",
        r#"modes:
  quiet:
    name: Quiet
    rules:
      nap:
        scope: household
        template: sleep-timer
rules:
  stories:
    scope: { profile: leo }
    template: daily-count-limit
    with: { limit: 3 }
  late:
    scope: { profile: leo }
    if: { counter: stories, at-least: 1 }
    then:
      - restrict: { volume.max: 40 }
  naps:
    scope: household
    counter: { name: nap, window: day }
    if: { counter: nap, at-least: 2 }
    then:
      - restrict: { volume.max: 30 }
  bedtime:"#,
    );
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let mut editor = Editor::new(&folder);
    editor.start(true).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    // The mode's `nap` keeps no counter; the counter `nap` that `naps` counts with is its own.
    made_and_undone(
        &mut node,
        &folder,
        "rule.remove",
        json!({ "rule": "nap", "mode": "quiet" }),
    );
    // `late` counts with the counter `stories` keeps.
    let error = refused(
        &mut node,
        &folder,
        &Caller::local(),
        "rule.remove",
        json!({ "rule": "stories" }),
    );
    assert_eq!(error.reason.as_deref(), Some("rule-in-use"), "{error:?}");
    assert!(error.message.contains("the rule 'late'"), "{error:?}");
    // `bedtime` keeps no counter.
    made_and_undone(
        &mut node,
        &folder,
        "rule.remove",
        json!({ "rule": "bedtime" }),
    );
}

/// A member removes Leo's profile, whose values on a screen sit beside Dad's, which the member may not be told of:
/// Leo's go with it, Dad's stay, and nothing of the answer names Dad; the step is taken back as it was made.
#[test]
fn a_profile_is_removed_beside_the_values_of_a_hidden_one() {
    let (_, folder) = start("remove-beside-hidden");
    let written = home(&folder)
        .replace(
            "    selectable-profiles: [family, leo]\n",
            "    selectable-profiles: [family]\n",
        )
        .replace("    scope: { profile: leo }\n", "    scope: household\n")
        .replace(
            "        leo: { core.next: none }\n",
            "        leo: { core.next: none }\n        dad: { core.next: group }\n",
        );
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let mut editor = Editor::new(&folder);
    editor.start(true).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = member();
    let arguments = json!({ "profile": "leo" });
    let previewed = command(
        &mut node,
        &member,
        "profile.remove",
        with_dry_run(&arguments),
    )
    .unwrap();
    let made = command(&mut node, &member, "profile.remove", arguments).unwrap();
    assert!(made.made, "{made:?}");
    assert_eq!(made.edits, previewed.edits);
    let answer = serde_json::to_string(&made).unwrap();
    assert!(!names(&answer, "dad"), "{answer}");
    let now = home(&folder);
    assert!(!now.contains("leo: { core.next: none }"), "{now}");
    assert!(now.contains("dad: { core.next: group }"), "{now}");
    node.config_undo(&member, &Undo { session: None }).unwrap();
    assert_eq!(home(&folder), written);
}
