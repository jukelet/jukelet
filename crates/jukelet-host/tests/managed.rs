//! Changes through the API go to the managed layer (ADR 0005, S-25): the maker's file is not rewritten, the
//! change is applied as a whole or not at all, and what is overridden can be asked for.

mod common;

use common::*;
use jukelet_api::config::{Edit, Effect};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_domain::tile::Live;
use jukelet_host::caller::{Caller, Role};
use jukelet_host::config::Layers;
use jukelet_host::config::managed::Managed;
use jukelet_host::node::Node;
use jukelet_host::server::{Server, Tick};
use jukelet_host::users::Users;
use jukelet_plugin_simulators::VirtualSurface;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn set(path: &[&str], value: Value) -> Edit {
    Edit::Set {
        path: path.iter().map(|key| (*key).into()).collect(),
        value,
    }
}

const RADIO: [&str; 5] = ["screens", "stories", "placements", "radio", "label"];

/// A folder of a test with the household in `home.yaml`, and where its managed layer is to be kept.
fn folder(name: &str) -> (PathBuf, Managed) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("managed")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    let managed = Managed::new(&folder, folder.join(".state/managed.yaml"));
    (folder, managed)
}

/// A node that runs the household of a folder, with its plugins and its managed layer.
struct Running {
    node: Node,
    plugins: Simulators,
    managed: Managed,
    folder: PathBuf,
    surface: Rc<RefCell<VirtualSurface>>,
}

fn running(name: &str) -> Running {
    let (folder, managed) = folder(name);
    let config = Layers::read(&folder, Some(managed.path()))
        .unwrap()
        .config()
        .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_events();
    let surface = plugins.surface.borrow().clone().unwrap();
    Running {
        node,
        plugins,
        managed,
        folder,
        surface,
    }
}

impl Running {
    fn change(&mut self, edits: &[Edit]) -> Result<Layers, Error> {
        (self.managed.change(&mut self.node, &self.plugins, edits)).map(|(layers, _)| layers)
    }

    /// What the second key of the deck shows: the radio's tile.
    fn radio(&self) -> Option<jukelet_plugin_api::surface::Image> {
        self.surface.borrow().image("deck", 0, 1).cloned()
    }
}

/// S-25, third point: a change from the panel does not rewrite the maker's file; it is an override in the
/// managed layer, and the node says that the value is defined in a file.
#[test]
fn a_change_is_kept_in_the_managed_layer_and_the_file_is_not_touched() {
    let mut home = running("change");
    let layers = home
        .change(&[set(&RADIO, json!("Trójka"))])
        .expect("the change is made");

    assert_eq!(home.radio(), drawn(None, "Trójka", Live::Idle));
    assert_eq!(
        std::fs::read_to_string(home.folder.join("home.yaml")).unwrap(),
        HOUSEHOLD
    );
    let written = std::fs::read_to_string(home.managed.path()).unwrap();
    assert!(
        written.starts_with("# The managed layer of this Jukelet's configuration"),
        "{written}"
    );
    assert!(
        written.ends_with(
            "schema: 1\nscreens:\n  stories:\n    placements:\n      radio:\n        label: \"Trójka\"\n"
        ),
        "{written}"
    );
    // What was written is what a node reads at its next start, and what the change returned.
    assert_eq!(
        Layers::read(&home.folder, Some(home.managed.path())).unwrap(),
        layers
    );
    assert_eq!(layers.config().as_ref(), Ok(home.node.config()));

    let overrides = home.managed.overrides().unwrap().overrides;
    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0].path, RADIO);
    assert_eq!(overrides[0].effect, Effect::Changes);
    assert_eq!(
        (overrides[0].before.clone(), overrides[0].after.clone()),
        (Some(json!("Radio")), Some(json!("Trójka")))
    );
    let defined = overrides[0]
        .defined
        .clone()
        .expect("the value is defined below");
    assert_eq!(defined.layer, "files");
    assert!(
        defined.document.ends_with("home.yaml"),
        "{}",
        defined.document
    );
    assert_eq!((defined.line, defined.column), (Some(20), Some(77)));

    // A second change adds to the first; dropping one leaves the other, and the file's value shows again.
    home.change(&[set(&["stations", "demo", "brightness"], json!(40))])
        .unwrap();
    assert_eq!(home.managed.overrides().unwrap().overrides.len(), 2);
    home.change(&[Edit::Drop {
        path: RADIO.map(String::from).to_vec(),
    }])
    .unwrap();
    assert_eq!(home.radio(), drawn(None, "Radio", Live::Idle));
    let overrides = home.managed.overrides().unwrap().overrides;
    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0].effect, Effect::Adds);
    assert_eq!(home.surface.borrow().brightness("deck"), Some(40));
}

#[test]
fn a_change_that_is_not_valid_or_cannot_be_applied_changes_nothing() {
    let mut home = running("refused");
    let sent = home.surface.borrow().received("deck");

    // Edits are made together: the label is not changed when the profile's screen is not there.
    let refused = home
        .change(&[
            set(&RADIO, json!("Trójka")),
            set(&["profiles", "family", "home"], json!("nowhere")),
        ])
        .unwrap_err();
    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (ErrorKind::Validation, Some("invalid-configuration"))
    );
    assert!(
        refused
            .message
            .ends_with("managed.yaml:7:11: profiles.family.home: there is no screen 'nowhere'"),
        "{}",
        refused.message
    );

    // A configuration that is valid and that the node cannot apply: the program has no such plugin.
    let refused = home
        .change(&[set(
            &["outputs", "kitchen"],
            json!({ "plugin": "no-such-plugin" }),
        )])
        .unwrap_err();
    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (ErrorKind::Unavailable, Some("not-applied"))
    );
    assert!(
        refused
            .message
            .contains("the plugin 'no-such-plugin' is not available"),
        "{}",
        refused.message
    );

    // An edit that cannot be made in the document.
    let refused = home.change(&[set(&[], json!(1))]).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Validation);

    assert!(!home.managed.path().exists(), "nothing was written");
    let left: Vec<_> = std::fs::read_dir(home.folder.join(".state"))
        .map(|entries| entries.flatten().map(|entry| entry.file_name()).collect())
        .unwrap_or_default();
    assert_eq!(
        left,
        [] as [std::ffi::OsString; 0],
        "nor left beside its place"
    );
    assert_eq!(
        home.surface.borrow().received("deck"),
        sent,
        "nothing was redrawn"
    );
    assert_eq!(home.radio(), drawn(None, "Radio", Live::Idle));
}

/// A state folder that cannot be written is found before the node is asked: nothing changes, not for a moment.
#[cfg(unix)]
#[test]
fn a_change_that_cannot_be_kept_is_not_made() {
    use std::os::unix::fs::PermissionsExt;

    let mut home = running("unkept");
    // The folder of the managed document may be read and not written.
    let state = home.folder.join(".state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(state.join("probe"), "").is_ok() {
        // Whoever runs this test may write everywhere, as root does; there is nothing to try then.
        return;
    }
    let before = home.node.config().clone();
    let sent = home.surface.borrow().received("deck");
    let refused = home.change(&[set(&RADIO, json!("Trójka"))]).unwrap_err();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (ErrorKind::Unavailable, Some("not-kept"))
    );
    assert!(
        refused.message.ends_with("nothing was changed"),
        "{}",
        refused.message
    );
    assert_eq!(home.node.config(), &before);
    assert_eq!(home.radio(), drawn(None, "Radio", Live::Idle));
    assert_eq!(
        home.surface.borrow().received("deck"),
        sent,
        "the node was not asked to apply what cannot be kept"
    );
    assert_eq!(home.node.take_events(), []);
    assert!(!home.managed.path().exists());
}

#[test]
fn a_managed_document_that_a_person_broke_is_not_written_over() {
    let mut home = running("broken");
    std::fs::create_dir_all(home.folder.join(".state")).unwrap();
    std::fs::write(home.managed.path(), "schema: 1\nscreens: [\n").unwrap();
    let refused = home.change(&[set(&RADIO, json!("Trójka"))]).unwrap_err();
    // That is the node's trouble, not a mistake of whoever asked for the change.
    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (ErrorKind::Unavailable, Some("unreadable-configuration"))
    );
    assert!(
        refused.message.contains("managed.yaml:2:10: "),
        "{}",
        refused.message
    );
    assert_eq!(
        std::fs::read_to_string(home.managed.path()).unwrap(),
        "schema: 1\nscreens: [\n"
    );
    // What a person wrote there by hand and is in order is kept by a change, apart from its comments.
    std::fs::write(
        home.managed.path(),
        "schema: 1\n# mine\nstations:\n  demo: { brightness: 30 }\n",
    )
    .unwrap();
    home.change(&[set(&RADIO, json!("Trójka"))]).unwrap();
    let written = std::fs::read_to_string(home.managed.path()).unwrap();
    assert!(
        written.contains("stations:\n  demo:\n    brightness: 30\n"),
        "{written}"
    );
    assert!(!written.contains("# mine"));
}

#[test]
fn the_api_changes_the_configuration_and_lists_the_overrides() {
    let (folder, managed) = folder("api");
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let said = |problems: Vec<_>| problems.iter().map(ToString::to_string).collect::<Vec<_>>();
        let layers = Layers::read(&folder, Some(managed.path())).map_err(said)?;
        let plugins = Simulators::default();
        let mut node = Node::start(&layers.config().map_err(said)?, &plugins, None)?;
        node.set_configuration(Box::new(Kept { managed, plugins }));
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let at = server.address();
    let label = |at| {
        get(at, "/api/v1/queries/surface.screen?surface=deck").json()["keys"][1]["label"].clone()
    };
    assert_eq!(label(at), "Radio");
    assert_eq!(
        get(at, "/api/v1/queries/node.overview").json()["keeps-changes"],
        true
    );
    assert_eq!(
        get(at, "/api/v1/queries/config.overrides").json(),
        json!({ "overrides": [] })
    );

    let change = json!({ "edits": [{ "set": { "path": RADIO, "value": "Trójka" } }] });
    let made = post(at, "/api/v1/commands/config.change", change);
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    assert_eq!(label(at), "Trójka");
    let overrides = get(at, "/api/v1/queries/config.overrides").json();
    assert_eq!(overrides["overrides"][0]["path"], json!(RADIO));
    assert_eq!(overrides["overrides"][0]["effect"], "changes");
    assert_eq!(overrides["overrides"][0]["before"], "Radio");
    assert_eq!(overrides["overrides"][0]["defined"]["layer"], "files");
    assert_eq!(overrides["overrides"][0]["defined"]["line"], 20);

    // A change that is not valid is refused with what is wrong, and changes nothing.
    let broken = json!({ "edits": [
        { "set": { "path": ["profiles", "family", "home"], "value": "nowhere" } },
        { "drop": { "path": RADIO } },
    ] });
    let refused = post(at, "/api/v1/commands/config.change", broken);
    assert_eq!(refused.status, 400);
    assert_eq!(refused.json()["reason"], "invalid-configuration");
    assert!(
        refused.json()["message"]
            .as_str()
            .unwrap()
            .contains("there is no screen 'nowhere'")
    );
    assert_eq!(label(at), "Trójka");
    let malformed = post(
        at,
        "/api/v1/commands/config.change",
        json!({ "edits": [{ "rename": {} }] }),
    );
    assert_eq!(
        (malformed.status, malformed.json()["reason"].clone()),
        (400, json!("malformed"))
    );
}

#[test]
fn a_caller_is_shown_the_overrides_it_may_edit_and_no_profile_hidden_from_it() {
    let (folder, managed) = folder("shown");
    let layers = Layers::read(&folder, Some(managed.path())).unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&layers.config().unwrap(), &plugins, None).unwrap();
    node.set_configuration(Box::new(Kept { managed, plugins }));
    node.use_users(Users::in_memory());
    let change = json!({ "edits": [
        { "set": { "path": RADIO, "value": "Trójka" } },
        { "set": { "path": ["profiles", "kids"], "value": { "name": "Kids", "home": "stories" } } },
        { "set": {
            "path": ["profiles", "ada-secret"],
            "value": { "name": "Ada", "home": "stories", "visibility": "private" },
        } },
        { "set": { "path": ["sources", "more"], "value": { "plugin": "simulated-source" } } },
    ] });
    let change = serde_json::from_value(change).unwrap();
    node.change_configuration(&Caller::local(), &change)
        .unwrap();
    let mut shown = |caller: &Caller| -> Vec<String> {
        (node.overrides(caller).unwrap().overrides.into_iter())
            .map(|each| each.path.join("."))
            .collect()
    };
    let every = shown(&Caller::local());
    for path in [
        "screens.stories.placements.radio.label",
        "profiles.kids.name",
        "profiles.ada-secret.visibility",
        "sources.more.plugin",
    ] {
        assert!(every.iter().any(|each| each == path), "{path}: {every:?}");
    }
    let ada = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    );
    assert_eq!(shown(&ada.unwrap()), every);
    // A member edits screens and public profiles: it is shown those, and neither the private profile, which it may not
    // be told of, nor the sources, which only an administrator edits.
    let family = BTreeSet::from(["family".parse().unwrap()]);
    let bob = Caller::user("bob", Role::Member, None, BTreeSet::new(), family).unwrap();
    let member = shown(&bob);
    assert_eq!(
        member,
        [
            "profiles.kids.home",
            "profiles.kids.name",
            "screens.stories.placements.radio.label"
        ],
    );
    // So is a member who may activate the private profile and not edit it: it is told of the profile, and is shown
    // only what it may edit all the same.
    let own = BTreeSet::from(["ada-secret".parse().unwrap()]);
    let eve = Caller::user("eve", Role::Member, None, own, BTreeSet::new()).unwrap();
    assert_eq!(shown(&eve), member);
}

#[test]
fn a_node_without_a_place_for_changes_refuses_them() {
    let server = Server::start("127.0.0.1:0".parse().unwrap(), |_media| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
        let node = Node::start(&config, &Simulators::default(), None)?;
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .unwrap();
    let at = server.address();
    let change = json!({ "edits": [{ "set": { "path": RADIO, "value": "Trójka" } }] });
    for refused in [
        post(at, "/api/v1/commands/config.change", change),
        get(at, "/api/v1/queries/config.overrides"),
    ] {
        assert_eq!(refused.status, 503);
        assert_eq!(refused.json()["kind"], "unavailable");
        assert_eq!(refused.json()["reason"], "no-managed-layer");
    }
}

/// ADR 0028: the state folder is not where the layer of files reads. A managed file that would become one of
/// the documents is refused before it is written, also while it does not exist yet.
#[test]
fn a_managed_file_among_the_documents_is_refused_before_it_exists() {
    let (folder, _) = folder("inside");
    let inside = folder.join("state/managed.yaml");
    let found = Layers::read(&folder, Some(&inside)).unwrap_err();
    assert!(
        found[0]
            .message
            .starts_with("the managed file is among the documents of"),
        "{}",
        found[0]
    );
    // A change is refused as well, and writes nothing.
    let config = Layers::read(&folder, None).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let managed = Managed::new(&folder, &inside);
    let refused = managed
        .change(&mut node, &plugins, &[set(&RADIO, json!("Trójka"))])
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("unreadable-configuration"));
    assert!(!folder.join("state").exists());

    // Below a folder whose name starts with a dot, or with a name that is no document's, it is in order.
    for allowed in [
        ".state/managed.yaml",
        "state/.managed.yaml",
        "state/managed.txt",
    ] {
        assert!(
            Layers::read(&folder, Some(&folder.join(allowed))).is_ok(),
            "{allowed}"
        );
    }
    assert!(Layers::read(&folder, Some(&folder.join("../outside/managed.yaml"))).is_ok());
}

/// A household whose one profile may pin what it finds in the tree of the simulated catalogue.
const EXPLORING: &str = r#"
schema: 1
sources:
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
  family: { name: Rodzina, home: stories, exploration: { pin-items: true } }
screens:
  stories:
    name: Stories
    placements:
      all: { order: 10, explore: catalogue, label: Everything }
      sam: { order: 20, explore: catalogue/sam }
"#;

/// The screen the deck shows, and the labels of its keys that have one.
fn deck(node: &Node) -> (String, Vec<String>) {
    let shown = node
        .screen(
            &Caller::local(),
            &jukelet_api::surface::Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .expect("the deck shows a screen");
    let labels = (shown.keys.iter())
        .map(|key| key.label.clone())
        .filter(|label| !label.is_empty())
        .collect();
    (shown.screen.to_string(), labels)
}

/// Opens the folder of the tree, holds the key of its one entry until its menu opens, and presses "pin".
fn pin_the_entry(
    node: &mut Node,
    surface: &Rc<RefCell<VirtualSurface>>,
) -> Vec<jukelet_core::Event> {
    surface.borrow_mut().press("deck", 0, 1).unwrap();
    node.pump();
    assert_eq!(deck(node).0, "@tree/catalogue/sam");
    surface.borrow_mut().hold("deck", 0, 1).unwrap();
    node.pump();
    node.advance(std::time::Duration::from_millis(700));
    surface.borrow_mut().release("deck", 0, 1).unwrap();
    node.pump();
    let menu = format!("@menu/{}", item("sam/1"));
    assert_eq!(deck(node).0, menu);
    node.take_events();
    surface.borrow_mut().press("deck", 0, 2).unwrap();
    node.pump();
    node.take_events()
}

/// S-06, last point: "pin" on the menu of an item places it on the library screen, after the screen's last
/// placement, as an override in the managed layer; the maker's file is not touched.
#[test]
fn an_item_pinned_from_exploration_is_a_placement_in_the_managed_layer() {
    let (folder, managed) = folder("pin");
    std::fs::write(folder.join("home.yaml"), EXPLORING).unwrap();
    let config = Layers::read(&folder, Some(managed.path()))
        .unwrap()
        .config()
        .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let surface = plugins.surface.borrow().clone().unwrap();
    let path = managed.path().to_path_buf();
    node.set_configuration(Box::new(Kept { managed, plugins }));
    node.take_events();

    let events = pin_the_entry(&mut node, &surface);
    let fire = item("sam/1");
    assert!(
        events.iter().any(|event| matches!(
            event,
            jukelet_core::Event::ItemPinned { item, screen, .. }
                if *item == fire && screen.to_string() == "stories"
        )),
        "{events:?}"
    );
    // The surface is back on the list the item was found on.
    assert_eq!(
        deck(&node),
        ("@tree/catalogue/sam".into(), vec!["Wielki pożar".into()])
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        EXPLORING
    );
    let name = fire.to_string().replacen("itm_", "pinned-", 1);
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.ends_with(&format!(
            "schema: 1\nscreens:\n  stories:\n    placements:\n      {name}:\n        item:\n          \
             path: \"sam/1\"\n          source: \"catalogue\"\n        order: 30\n"
        )),
        "{written}"
    );
    assert_eq!(
        node.take_log(),
        ["the item 'sam/1' of the source 'catalogue' was pinned to the screen 'stories'"]
    );

    // The library screen has the item after its other keys, under the item's own name.
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    assert_eq!(
        deck(&node),
        (
            "stories".into(),
            ["Everything", "sam", "Wielki pożar"]
                .map(String::from)
                .to_vec()
        )
    );

    // A screen that has the item is not given it again: the key is refused and nothing is written.
    let events = pin_the_entry(&mut node, &surface);
    assert!(
        events.iter().any(|event| matches!(
            event,
            jukelet_core::Event::ItemNotPinned {
                why: jukelet_core::NotPinned::AlreadyThere,
                ..
            }
        )),
        "{events:?}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), written);
}

#[test]
fn a_node_that_keeps_no_changes_refuses_a_pin_and_says_why() {
    let mut home = household(EXPLORING);
    home.node.take_log();
    let events = pin_the_entry(&mut home.node, &home.surface);
    assert!(
        events.iter().any(|event| matches!(
            event,
            jukelet_core::Event::ItemNotPinned {
                why: jukelet_core::NotPinned::NotKept,
                ..
            }
        )),
        "{events:?}"
    );
    // The menu stays, and the log says what the node lacks.
    assert!(deck(&home.node).0.starts_with("@menu/"));
    let log = home.node.take_log();
    assert!(
        log.len() == 1
            && log[0].starts_with(
                "the item 'sam/1' of the source 'catalogue' was not pinned to the screen 'stories': "
            ),
        "{log:?}"
    );
}

/// "Pin" pressed twice before the node looks at its devices pins once: the second press is taken while the first
/// is being placed, and is left.
#[test]
fn a_second_press_on_pin_waits_until_the_first_is_answered() {
    let (folder, managed) = folder("pin-twice");
    std::fs::write(folder.join("home.yaml"), EXPLORING).unwrap();
    let config = Layers::read(&folder, Some(managed.path()))
        .unwrap()
        .config()
        .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let surface = plugins.surface.borrow().clone().unwrap();
    node.set_configuration(Box::new(Kept { managed, plugins }));

    surface.borrow_mut().press("deck", 0, 1).unwrap();
    node.pump();
    surface.borrow_mut().hold("deck", 0, 1).unwrap();
    node.pump();
    node.advance(std::time::Duration::from_millis(700));
    surface.borrow_mut().release("deck", 0, 1).unwrap();
    node.pump();
    node.take_events();
    surface.borrow_mut().press("deck", 0, 2).unwrap();
    surface.borrow_mut().press("deck", 0, 2).unwrap();
    node.pump();
    let events = node.take_events();
    let pinned = (events.iter())
        .filter(|event| matches!(event, jukelet_core::Event::ItemPinned { .. }))
        .count();
    let refused =
        (events.iter()).any(|event| matches!(event, jukelet_core::Event::ItemNotPinned { .. }));
    assert!(pinned == 1 && !refused, "{events:?}");
    assert_eq!(deck(&node).0, "@tree/catalogue/sam");
}
