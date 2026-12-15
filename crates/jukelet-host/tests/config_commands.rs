//! The commands that change the configuration one thing at a time (F-MCP-3, F-SCR-4, S-05): each is made into the
//! edits of `config.change` and goes its way, checked as a whole, written into the household's documents in place as
//! one step of the history that `config.undo` takes back; with `dry-run` it says what it would change and changes
//! nothing.

mod common;

use common::*;
use jukelet_api::behaviour::{ClearBehaviour, Explain, SetBehaviour};
use jukelet_api::config::{Edited, Undo};
use jukelet_api::error::ErrorKind;
use jukelet_api::screen::{
    CreateScreen, GetScreen, LayoutMode, ListScreens, RemoveScreen, ScreenPart, TemplateChoice,
    UpdateScreen,
};
use jukelet_api::search::{Search, SearchState};
use jukelet_api::surface::{Gesture, Screen};
use jukelet_api::tile::{
    ActionStep, AddTile, BindTile, Binding, GridCell, HideTile, ItemAtSource, MoveTile, RemoveTile,
    ShowTile, TileContent, TileItem, TilePart, TilePosition, UnbindTile, UpdateTile,
};
use jukelet_api::token::Scope;
use jukelet_host::caller::{Caller, Grants, Role};
use jukelet_host::config::Layers;
use jukelet_host::config::editor::Editor;
use jukelet_host::node::Node;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// A household as a person wrote it, with comments, a source that searches and a second screen with a fixed layout.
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
  leo:
    name: Leo
    home: music
    screens: [music, grid]
screens:
  music:
    name: Music
    placements:
      # The first tune stays first.
      tune: { order: 10, item: { source: streaming, path: tune }, label: Tune }
      zebra: { order: 20, item: { source: streaming, path: library/news }, label: Zebra }
  grid:
    name: Grid
    layout:
      mode: fixed
      variants:
        "3x2": { one: [1, 1] }
    placements:
      one: { order: 10, label: One, action: say.time }
"#;

fn key<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    text.parse().unwrap()
}

fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("config-commands")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), WRITTEN).unwrap();
    folder
}

/// A node of the household in its own folder, with the account of its service signed in and what changes its
/// documents.
fn start(name: &str) -> (Node, PathBuf) {
    let folder = folder(name);
    (start_in(&folder), folder)
}

/// A node of the household whose documents are in `folder`, as [`start`] makes it.
fn start_in(folder: &Path) -> Node {
    let config = Layers::read(folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_events();
    let mut editor = Editor::new(folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    node
}

fn home(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("home.yaml")).unwrap()
}

/// The labels of the keys the deck shows.
fn labels(node: &mut Node) -> Vec<String> {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap();
    shown.keys.into_iter().map(|key| key.label).collect()
}

fn add(screen: &str, content: Option<TileContent>, label: Option<&str>) -> AddTile {
    AddTile {
        screen: key(screen),
        tile: None,
        content,
        label: label.map(str::to_owned),
        icon: None,
        at: None,
        dry_run: false,
        session: None,
        description: None,
    }
}

fn at_source(path: &str) -> Option<TileContent> {
    Some(TileContent::Item(TileItem::AtSource(ItemAtSource {
        source: "streaming".into(),
        path: path.into(),
    })))
}

/// The tiles of a screen in its order, by their keys.
fn tiles(node: &mut Node, screen: &str) -> Vec<(String, i32)> {
    let screen = node
        .screen_get(
            &Caller::local(),
            &GetScreen {
                screen: key(screen),
            },
        )
        .unwrap();
    (screen.tiles.into_iter())
        .map(|tile| (tile.tile.to_string(), tile.order))
        .collect()
}

/// S-05 as the API serves it: an assistant searches, asks what adding the item would change, adds it, sees it on the
/// device, and takes it back with `config.undo` of its session. The comment a person wrote stays throughout.
#[test]
fn s05_an_item_found_is_added_with_a_preview_and_taken_back() {
    let (mut node, folder) = start("s05");
    let local = Caller::local();
    let found = node
        .search(
            &local,
            &Search {
                source: key("streaming"),
                query: "News".into(),
                types: None,
                station: None,
                profile: None,
                cursor: None,
                limit: None,
            },
        )
        .unwrap();
    assert_eq!(found.state, SearchState::Found);
    let item = &found.items[0];
    let mut command = add("music", at_source(&item.path), Some("Evening news"));
    command.session = Some("assistant-1".into());
    command.at = Some(TilePosition::After(key("tune")));

    // The preview says what would change, and nothing is.
    let preview = node
        .tile_add(
            &local,
            &AddTile {
                dry_run: true,
                ..command.clone()
            },
        )
        .unwrap();
    assert!(!preview.made && preview.step.is_none());
    assert_eq!(preview.key, "evening-news");
    assert!(
        preview
            .patch
            .starts_with("--- a/home.yaml\n+++ b/home.yaml\n"),
        "{}",
        preview.patch
    );
    // Only the lines it adds, none around them, and none taken away.
    let added: Vec<&str> = (preview.patch.lines().skip(3))
        .map(|line| line.strip_prefix('+').expect("only lines added"))
        .collect();
    assert_eq!(
        added,
        [
            "      evening-news:",
            "        item:",
            "          path: library/news",
            "          source: streaming",
            "        label: Evening news",
            "        order: 15",
        ]
    );
    assert!(!preview.patch.contains("first tune"), "no line around it");
    assert_eq!(home(&folder), WRITTEN);
    assert!(!labels(&mut node).contains(&"Evening news".to_owned()));

    // Made, it is a step of the history, on the device at once, and the comment stays.
    let made = node.tile_add(&local, &command).unwrap();
    assert!(made.made);
    assert_eq!(made.patch, preview.patch);
    let step = made.step.clone().expect("a step of the history");
    assert!(home(&folder).contains("# The first tune stays first."));
    assert!(home(&folder).contains("evening-news"));
    assert_eq!(labels(&mut node)[..3], ["Tune", "Evening news", "Zebra"]);
    assert_eq!(
        tiles(&mut node, "music"),
        [
            ("tune".into(), 10),
            ("evening-news".into(), 15),
            ("zebra".into(), 20)
        ]
    );

    // "Undo that": the session's step is taken back, and the documents are as the person wrote them.
    let undone = node
        .config_undo(
            &local,
            &Undo {
                session: Some("assistant-1".into()),
            },
        )
        .unwrap();
    assert_eq!(undone, step);
    assert_eq!(home(&folder), WRITTEN);
    assert!(!labels(&mut node).contains(&"Evening news".to_owned()));
}

/// A tile goes where F-SCR-4 says: at the end, before or after a tile, in the alphabet's order, and where there is no
/// room between two orders the screen's tiles are numbered anew.
#[test]
fn a_tile_goes_where_its_position_says() {
    let (mut node, _folder) = start("positions");
    let local = Caller::local();
    let mut end = add("music", at_source("tune"), Some("Again"));
    end.tile = Some(key("again"));
    assert_eq!(node.tile_add(&local, &end).unwrap().key, "again");
    // The alphabet puts it before the first tile whose name comes after its own.
    let mut alpha = add("music", at_source("tune"), Some("Mango"));
    alpha.at = Some(TilePosition::Alphabetical);
    node.tile_add(&local, &alpha).unwrap();
    assert_eq!(
        tiles(&mut node, "music"),
        [
            ("mango".into(), 0),
            ("tune".into(), 10),
            ("zebra".into(), 20),
            ("again".into(), 30)
        ]
    );
    // Between two orders there is room, until there is none: then the tiles are numbered anew in tens.
    let after = |label: &str, tile: &str| {
        let mut command = add("music", at_source("tune"), Some(label));
        command.at = Some(TilePosition::After(key(tile)));
        command
    };
    let mut before = add("music", at_source("tune"), Some("Kiwi"));
    before.at = Some(TilePosition::Before(key("zebra")));
    assert_eq!(node.tile_add(&local, &before).unwrap().edits.len(), 1);
    node.tile_add(&local, &after("Lime", "kiwi")).unwrap();
    node.tile_add(&local, &after("Fig", "kiwi")).unwrap();
    let renumbered = node.tile_add(&local, &after("Date", "kiwi")).unwrap();
    assert!(renumbered.edits.len() > 1, "{:?}", renumbered.edits);
    assert_eq!(
        tiles(&mut node, "music"),
        [
            ("mango".into(), 10),
            ("tune".into(), 20),
            ("kiwi".into(), 30),
            ("date".into(), 40),
            ("fig".into(), 50),
            ("lime".into(), 60),
            ("zebra".into(), 70),
            ("again".into(), 80)
        ]
    );

    // A move keeps the others in their order.
    node.tile_move(
        &local,
        &MoveTile {
            screen: key("music"),
            tile: key("again"),
            at: TilePosition::Before(key("tune")),
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    let keys: Vec<String> = tiles(&mut node, "music")
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(
        keys,
        [
            "mango", "again", "tune", "kiwi", "date", "fig", "lime", "zebra"
        ]
    );

    // A key the screen has, and a tile that is not there, are refused.
    let mut taken = add("music", None, Some("Tune"));
    taken.tile = Some(key("tune"));
    assert_eq!(
        node.tile_add(&local, &taken).unwrap_err().reason.as_deref(),
        Some("key-taken")
    );
    let mut nowhere = add("music", None, Some("X"));
    nowhere.at = Some(TilePosition::After(key("nothing")));
    assert_eq!(
        node.tile_add(&local, &nowhere)
            .unwrap_err()
            .reason
            .as_deref(),
        Some("no-such-tile")
    );
}

/// On a fixed layout a tile takes a key of a variant, given or the first free one, and a key that a tile takes is
/// refused.
#[test]
fn a_tile_takes_a_key_of_a_fixed_layout() {
    let (mut node, folder) = start("cells");
    let local = Caller::local();
    let action = |name: &str| {
        Some(TileContent::Action(ActionStep {
            action: name.into(),
            with: None,
        }))
    };
    let mut free = add("grid", action("say.profile"), Some("Who"));
    free.at = Some(TilePosition::FirstFree);
    let added = node.tile_add(&local, &free).unwrap();
    assert!(
        (added.edits.iter()).any(|edit| serde_json::to_string(edit)
            .unwrap()
            .contains(r#"["screens","grid","layout","variants","3x2","who"]"#)),
        "{:?}",
        added.edits
    );
    let detail = node
        .screen_get(
            &local,
            &GetScreen {
                screen: key("grid"),
            },
        )
        .unwrap();
    let who = detail
        .tiles
        .iter()
        .find(|tile| tile.tile.as_str() == "who")
        .unwrap();
    assert_eq!((who.cells[0].row, who.cells[0].column), (1, 2));

    let cell = |row, column| {
        TilePosition::Cell(GridCell {
            variant: "3x2".into(),
            row,
            column,
        })
    };
    let mut taken = add("grid", action("say.time"), Some("Time"));
    taken.at = Some(cell(1, 1));
    assert_eq!(
        node.tile_add(&local, &taken).unwrap_err().reason.as_deref(),
        Some("cell-taken")
    );
    let moved = node
        .tile_move(
            &local,
            &MoveTile {
                screen: key("grid"),
                tile: key("one"),
                at: cell(2, 3),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap();
    assert_eq!(moved.edits.len(), 1, "the order stays: {:?}", moved.edits);
    let detail = node
        .screen_get(
            &local,
            &GetScreen {
                screen: key("grid"),
            },
        )
        .unwrap();
    let one = detail
        .tiles
        .iter()
        .find(|tile| tile.tile.as_str() == "one")
        .unwrap();
    assert_eq!((one.cells[0].row, one.cells[0].column), (2, 3));

    // A grid has one name: another spelling of it is no grid, and writes no second variant that two tiles could share
    // a key in.
    for spelling in ["3X2", "03x2", "3x02", "+3x2", " 3x2"] {
        let mut spelled = add("grid", action("say.time"), Some("Time"));
        spelled.at = Some(TilePosition::Cell(GridCell {
            variant: spelling.into(),
            row: 2,
            column: 3,
        }));
        let refused = node.tile_add(&local, &spelled).unwrap_err();
        assert_eq!(refused.reason.as_deref(), Some("malformed"), "{spelling}");
    }
    // A screen laid out automatically has no cells to put a tile in.
    let mut automatic = add("music", action("say.time"), Some("Time"));
    automatic.at = Some(cell(1, 1));
    let refused = node.tile_add(&local, &automatic).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("not-fixed"));
    assert_eq!(home(&folder).matches("\"3x2\"").count(), 1);
    assert!(!home(&folder).contains("Time"));
}

/// A tile is changed, bound, hidden for a profile, shown again and taken away, each a step.
#[test]
fn a_tile_is_changed_bound_hidden_and_removed() {
    let (mut node, folder) = start("tile");
    let local = Caller::local();
    node.tile_update(
        &local,
        &UpdateTile {
            screen: key("music"),
            tile: key("zebra"),
            content: None,
            label: Some("Zebra stories".into()),
            icon: None,
            unset: Vec::new(),
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    assert!(labels(&mut node).contains(&"Zebra stories".to_owned()));
    node.tile_update(
        &local,
        &UpdateTile {
            screen: key("music"),
            tile: key("zebra"),
            content: Some(TileContent::Action(ActionStep {
                action: "say.time".into(),
                with: None,
            })),
            label: None,
            icon: None,
            unset: vec![TilePart::Label],
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    let detail = node
        .screen_get(
            &local,
            &GetScreen {
                screen: key("music"),
            },
        )
        .unwrap();
    let zebra = detail
        .tiles
        .iter()
        .find(|tile| tile.tile.as_str() == "zebra")
        .unwrap();
    assert_eq!(zebra.label, None);
    assert_eq!(
        zebra.content,
        Some(TileContent::Action(ActionStep {
            action: "say.time".into(),
            with: None
        }))
    );

    let bind = BindTile {
        screen: key("music"),
        tile: key("tune"),
        gesture: Gesture::LongPress,
        action: Binding::Steps(vec![
            ActionStep {
                action: "volume.set".into(),
                with: Some(json!({ "percent": 20 })),
            },
            ActionStep {
                action: "tile.default".into(),
                with: None,
            },
        ]),
        dry_run: false,
        session: None,
        description: None,
    };
    node.tile_bind(&local, &bind).unwrap();
    assert!(home(&folder).contains("long-press"));
    let detail = node
        .screen_get(
            &local,
            &GetScreen {
                screen: key("music"),
            },
        )
        .unwrap();
    assert_eq!(detail.tiles[0].bound, ["long-press"]);
    let unbind = UnbindTile {
        screen: key("music"),
        tile: key("tune"),
        gesture: Gesture::LongPress,
        dry_run: false,
        session: None,
        description: None,
    };
    assert!(node.tile_unbind(&local, &unbind).unwrap().step.is_some());
    assert!(!home(&folder).contains("long-press"));
    // Unbinding what is not bound changes nothing.
    let again = node.tile_unbind(&local, &unbind).unwrap();
    assert!(again.made && again.step.is_none() && again.edits.is_empty());

    // Hidden for Leo, whose list of screens holds it now with the tile among its hidden placements.
    let hide = HideTile {
        screen: key("music"),
        tile: key("tune"),
        profile: key("leo"),
        dry_run: false,
        session: None,
        description: None,
    };
    node.tile_hide_for(&local, &hide).unwrap();
    assert!(home(&folder).contains("hidden-placements"));
    let show = ShowTile {
        screen: key("music"),
        tile: key("tune"),
        profile: key("leo"),
        dry_run: false,
        session: None,
        description: None,
    };
    node.tile_show_for(&local, &show).unwrap();
    assert!(!home(&folder).contains("hidden-placements"));
    // A profile without a list of screens sees every screen, those made later too: it is not given a list of today's
    // screens, which would keep it from them, but asked for one.
    let family = node
        .tile_hide_for(
            &local,
            &HideTile {
                profile: key("family"),
                dry_run: true,
                ..hide.clone()
            },
        )
        .unwrap_err();
    assert_eq!(family.reason.as_deref(), Some("screens-list-needed"));
    assert_eq!(
        family.message,
        "the profile 'family' sees every screen; give it a list of its screens first"
    );

    // A tile a profile hides is taken out of its list as it is removed, which the configuration would refuse otherwise.
    node.tile_hide_for(&local, &hide).unwrap();
    let removed = node
        .tile_remove(
            &local,
            &RemoveTile {
                screen: key("music"),
                tile: key("tune"),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap();
    assert_eq!(removed.edits.len(), 2, "{:?}", removed.edits);
    assert!(!home(&folder).contains("tune:"));
    assert!(home(&folder).contains("# The family's jukebox."));
}

/// What the configuration would not take is refused with the path and the reason, and nothing is changed: an action
/// the node does not know, a screen still in use.
#[test]
fn a_change_the_configuration_would_not_take_is_refused_with_its_path() {
    let (mut node, folder) = start("refused");
    let local = Caller::local();
    let refused = node
        .tile_bind(
            &local,
            &BindTile {
                screen: key("music"),
                tile: key("tune"),
                gesture: Gesture::Press,
                action: Binding::One(ActionStep {
                    action: "rocket.launch".into(),
                    with: None,
                }),
                dry_run: true,
                session: None,
                description: None,
            },
        )
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Validation);
    assert!(
        refused.message.contains("rocket.launch"),
        "{}",
        refused.message
    );

    let refused = node
        .screen_remove(
            &local,
            &RemoveScreen {
                screen: key("music"),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("screen-in-use"));
    assert_eq!(
        refused.message,
        "the screen 'music' cannot be removed: it is the home screen of the profile 'family'"
    );
    let refused = node
        .tile_add(&local, &add("nowhere", None, Some("X")))
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("no-such-screen"));
    assert_eq!(home(&folder), WRITTEN);
}

/// A screen is made, changed and taken away, and a tile opens it.
#[test]
fn a_screen_is_made_changed_and_removed() {
    let (mut node, folder) = start("screens");
    let local = Caller::local();
    let made = node
        .screen_create(
            &local,
            &CreateScreen {
                screen: None,
                name: "Bajki na dobranoc".into(),
                template: None,
                layout: Some(LayoutMode::Automatic),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap();
    assert_eq!(made.key, "bajki-na-dobranoc");
    let listed = node.screen_list(&local, &ListScreens {}).unwrap();
    assert!((listed.screens.iter()).any(|screen| screen.screen.to_string() == "bajki-na-dobranoc"));
    node.screen_update(
        &local,
        &UpdateScreen {
            screen: key("bajki-na-dobranoc"),
            name: Some("Bajki".into()),
            template: None,
            layout: None,
            unset: Vec::new(),
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    assert!(home(&folder).contains("name: Bajki"));
    node.tile_add(
        &local,
        &add(
            "music",
            Some(TileContent::Screen("bajki-na-dobranoc".into())),
            None,
        ),
    )
    .unwrap();
    // Still opened by a tile: refused until the tile goes.
    let remove = RemoveScreen {
        screen: key("bajki-na-dobranoc"),
        dry_run: false,
        session: None,
        description: None,
    };
    let refused = node.screen_remove(&local, &remove).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("screen-in-use"));
    assert_eq!(
        refused.message,
        "the screen 'bajki-na-dobranoc' cannot be removed: the tile 'bajki-na-dobranoc' of the screen 'music' opens it"
    );
    node.tile_remove(
        &local,
        &RemoveTile {
            screen: key("music"),
            tile: key("bajki-na-dobranoc"),
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    node.screen_remove(&local, &remove).unwrap();
    assert!(!home(&folder).contains("Bajki"));
}

/// A behaviour is set at a rung and cleared, and `behaviour.explain` says where its value comes from.
#[test]
fn a_behaviour_is_set_and_cleared_at_a_place_of_the_cascade() {
    let (mut node, folder) = start("behaviours");
    let local = Caller::local();
    let explain = |node: &mut Node| {
        node.explain(
            &local,
            &Explain {
                behaviour: "core.next".into(),
                profile: Some(key("leo")),
                station: None,
                screen: Some(key("music")),
                placement: Some(key("tune")),
                item: None,
                item_type: None,
            },
        )
        .unwrap()
    };
    let set = SetBehaviour {
        behaviour: "core.next".into(),
        value: json!("none"),
        profile: Some(key("leo")),
        item_type: None,
        screen: Some(key("music")),
        tile: None,
        item: None,
        dry_run: false,
        session: None,
        description: None,
    };
    let made = node.behaviour_set(&local, &set).unwrap();
    assert_eq!(made.key, "core.next");
    let explained = explain(&mut node);
    assert_eq!(explained.value, json!("none"));
    assert_eq!(explained.found[0].rung, 7);
    assert!(home(&folder).contains("core.next: none"));

    // A value the behaviour does not take is refused, and a place that cannot be is said.
    let refused = node
        .behaviour_set(
            &local,
            &SetBehaviour {
                value: json!("sideways"),
                ..set.clone()
            },
        )
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Validation);
    let refused = node
        .behaviour_set(
            &local,
            &SetBehaviour {
                item_type: Some("album".into()),
                ..set.clone()
            },
        )
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("malformed"));

    let clear = ClearBehaviour {
        behaviour: "core.next".into(),
        profile: Some(key("leo")),
        item_type: None,
        screen: Some(key("music")),
        tile: None,
        item: None,
        dry_run: false,
        session: None,
        description: None,
    };
    node.behaviour_clear(&local, &clear).unwrap();
    assert_eq!(explain(&mut node).found.len(), 1, "the default alone");
    assert!(!home(&folder).contains("core.next"));
}

/// Who may: a guest edits nothing; a member's token edits screens, and is held for a person's confirmation where the
/// change reaches a profile; its steps are its own to take back.
#[test]
fn the_commands_are_checked_as_config_change_is() {
    let (mut node, folder) = start("permissions");
    let guest = Caller::user("guest", Role::Guest, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let refused = node
        .tile_add(&guest, &add("music", at_source("tune"), Some("Again")))
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Permission);
    let everyone = ["family", "leo"]
        .map(key)
        .into_iter()
        .collect::<BTreeSet<_>>();
    let member =
        Caller::user("ada", Role::Member, None, BTreeSet::new(), everyone.clone()).unwrap();
    let token = member
        .with_token(
            "assistant",
            &Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    let made = node
        .tile_add(&token, &add("music", at_source("tune"), Some("Again")))
        .unwrap();
    assert!(made.step.is_some());
    let refused = node
        .tile_hide_for(
            &token,
            &HideTile {
                screen: key("music"),
                tile: key("again"),
                profile: key("leo"),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("confirmation-needed"));
    // A removal, and a key that switches the profile, starts or stops a mode or sends a request, wait for a person;
    // another action is bound at once. A dry run of any of them changes nothing, and is answered at once.
    let remove = |dry_run: bool| RemoveTile {
        screen: key("music"),
        tile: key("again"),
        dry_run,
        session: None,
        description: None,
    };
    let refused = node.tile_remove(&token, &remove(false)).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("confirmation-needed"));
    let previewed = node.tile_remove(&token, &remove(true)).unwrap();
    assert!(
        !previewed.made && previewed.patch.contains("again"),
        "{previewed:?}"
    );
    let bind = |action: &str, with: Option<Value>, dry_run: bool| BindTile {
        screen: key("music"),
        tile: key("again"),
        gesture: Gesture::LongPress,
        action: Binding::Steps(vec![
            ActionStep {
                action: "say.time".into(),
                with: None,
            },
            ActionStep {
                action: action.into(),
                with,
            },
        ]),
        dry_run,
        session: None,
        description: None,
    };
    for (action, with) in [
        ("profile.switch", Some(json!({ "profile": "leo" }))),
        ("mode.stop", None),
    ] {
        let refused = (node.tile_bind(&token, &bind(action, with.clone(), false))).unwrap_err();
        assert_eq!(
            refused.reason.as_deref(),
            Some("confirmation-needed"),
            "{action}"
        );
        // The dry run is checked as the change would be: `mode.stop` is no key's action.
        let previewed = node.tile_bind(&token, &bind(action, with, true));
        match action {
            "mode.stop" => assert_eq!(
                previewed.unwrap_err().reason.as_deref(),
                Some("invalid-configuration")
            ),
            _ => {
                let previewed = previewed.unwrap();
                assert!(
                    !previewed.made && previewed.patch.contains(action),
                    "{previewed:?}"
                );
            }
        }
    }
    let hide = HideTile {
        screen: key("music"),
        tile: key("again"),
        profile: key("leo"),
        dry_run: true,
        session: None,
        description: None,
    };
    assert!(!node.tile_hide_for(&token, &hide).unwrap().made);
    assert_eq!(home(&folder).matches("again").count(), 1);
    node.tile_bind(&token, &bind("say.time", None, true))
        .unwrap();
    node.tile_remove(&Caller::local(), &remove(true)).unwrap();
    assert_eq!(
        node.config_undo(&token, &Undo { session: None }),
        Ok(made.step.unwrap())
    );
    assert_eq!(home(&folder), WRITTEN);
    let refused = node
        .tile_add(
            &Caller::anonymous(),
            &add("music", at_source("tune"), Some("Again")),
        )
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Authentication);
}

/// What a command answers is JSON as the API's documents describe it.
#[test]
fn an_answer_reads_back() {
    let (mut node, _folder) = start("answer");
    let made = node
        .tile_add(
            &Caller::local(),
            &AddTile {
                dry_run: true,
                ..add("music", at_source("tune"), None)
            },
        )
        .unwrap();
    let value: Value = serde_json::to_value(&made).unwrap();
    assert_eq!(value["key"], "tune-2");
    assert_eq!(value["made"], false);
    let back: Edited = serde_json::from_value(value).unwrap();
    assert_eq!(back, made);
}

/// A household that shows a pack's screen, whose tiles the pack says.
const WITH_PACK: &str = r#"schema: 1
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
  family: { name: Family, home: tales/stories }
  leo: { name: Leo, home: tales/stories }
"#;

const PACK_MANIFEST: &str = "schema: 1\nid: tales\nname: { en: Tales }\nversion: 1.0.0\n";

const PACK_SCREENS: &str = r#"schema: 1
screens:
  stories:
    name: Stories
    placements:
      louder: { order: 10, label: Louder, action: volume.step, with: { by: 5 } }
      wolf: { order: 20, label: Wolf, action: say.time }
  more:
    name: More
"#;

/// A node of [`WITH_PACK`] with the pack `tales` among its packs.
fn start_with_pack(name: &str) -> (Node, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("config-commands")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    let home = folder.join("home");
    let pack = folder.join("packs/tales");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(home.join("home.yaml"), WITH_PACK).unwrap();
    std::fs::write(pack.join("pack.yaml"), PACK_MANIFEST).unwrap();
    std::fs::write(pack.join("stories.yaml"), PACK_SCREENS).unwrap();
    let packs = folder.join("packs");
    let config = Layers::read_with_packs(&home, Some(&packs))
        .unwrap()
        .config()
        .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&home).with_packs(&packs);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    (node, home)
}

/// A tile a pack says is changed so that nothing of what the pack said of what it changed stays beside the new: the
/// pack's `with: { by: 5 }` goes with its `volume.step`, and a `profile.switch` has `with: { profile }` alone.
#[test]
fn a_tile_of_a_pack_is_changed_whole() {
    let (mut node, _home) = start_with_pack("pack-update");
    let local = Caller::local();
    let made = node
        .tile_update(
            &local,
            &UpdateTile {
                screen: key("tales/stories"),
                tile: key("louder"),
                content: Some(TileContent::Action(ActionStep {
                    action: "profile.switch".into(),
                    with: Some(json!({ "profile": "leo" })),
                })),
                label: Some("Leo".into()),
                icon: None,
                unset: Vec::new(),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .expect("the pack's `by` does not stay beside `profile`");
    assert!(made.step.is_some());
    let detail = node
        .screen_get(
            &local,
            &GetScreen {
                screen: key("tales/stories"),
            },
        )
        .unwrap();
    let louder = detail
        .tiles
        .iter()
        .find(|tile| tile.tile.as_str() == "louder")
        .unwrap();
    assert_eq!(
        louder.content,
        Some(TileContent::Action(ActionStep {
            action: "profile.switch".into(),
            with: Some(json!({ "profile": "leo" })),
        }))
    );
}

/// What a pack says and the household took away is not made anew under its key: the new would be merged with what the
/// pack says. A key made from a label passes it over, and one given is refused.
#[test]
fn a_key_a_pack_has_is_not_given_to_something_new() {
    let (mut node, _home) = start_with_pack("pack-keys");
    let local = Caller::local();
    node.tile_remove(
        &local,
        &RemoveTile {
            screen: key("tales/stories"),
            tile: key("wolf"),
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    let made = node
        .tile_add(&local, &add("tales/stories", None, Some("Wolf")))
        .unwrap();
    assert_eq!(made.key, "wolf-2");
    let mut given = add("tales/stories", None, Some("Wolf"));
    given.tile = Some(key("wolf"));
    assert_eq!(
        node.tile_add(&local, &given).unwrap_err().reason.as_deref(),
        Some("key-taken")
    );

    node.screen_remove(
        &local,
        &RemoveScreen {
            screen: key("tales/more"),
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    let refused = node
        .screen_create(
            &local,
            &CreateScreen {
                screen: Some(key("tales/more")),
                name: "More".into(),
                template: None,
                layout: None,
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap_err();
    assert_eq!(
        refused.reason.as_deref(),
        Some("key-taken"),
        "{}",
        refused.message
    );
}

/// A tile that has behaviours of a private profile is shown to a member who may not see the profile as `config.get`
/// lists it: under its key, with its label and content, the profile's key read `private` among the profiles it names.
/// A change of its label writes within the tile whose behaviours are written for the profile, so its patch, which a
/// tile written on one line would show the key in, is withheld from the member (D610); whoever may see the profile is
/// given it, and is told of it.
#[test]
fn a_tile_of_a_private_profile_is_listed_with_the_profile_private() {
    let written = WRITTEN
        .replace(
            "  leo:\n",
            "  dad: { name: Dad, home: music, visibility: private }\n  leo:\n",
        )
        .replace(
            "      zebra:",
            "      dad:\n        order: 15\n        label: Dad\n        icon: { emoji: \"🧔\" }\n        item: { source: streaming, path: tune }\n        behaviours: { profiles: { dad: { core.next: group } } }\n      zebra:",
        );
    let folder = folder("private-tile");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let music = GetScreen {
        screen: key("music"),
    };

    let shown = node.screen_get(&member, &music).unwrap();
    assert_eq!(shown.tiles[1].tile.to_string(), "dad");
    assert_eq!(shown.tiles[1].label.as_deref(), Some("Dad"));
    assert_eq!(shown.tiles[1].profiles, ["private"]);
    let seen = node.screen_get(&Caller::local(), &music).unwrap();
    assert_eq!(seen.tiles[1].tile.to_string(), "dad");
    assert_eq!(seen.tiles[1].label.as_deref(), Some("Dad"));
    assert_eq!(seen.tiles[1].profiles, ["dad"]);

    let relabel = UpdateTile {
        screen: key("music"),
        tile: key("dad"),
        content: None,
        label: Some("Daddy".into()),
        icon: None,
        unset: Vec::new(),
        dry_run: true,
        session: None,
        description: None,
    };
    let answer = node.tile_update(&member, &relabel).unwrap();
    assert!(
        answer.patch.is_empty() && answer.patch_withheld,
        "{answer:?}"
    );
    assert!(answer.profiles.is_empty());
    let answer = node.tile_update(&Caller::local(), &relabel).unwrap();
    assert!(answer.patch.contains("Daddy"), "{}", answer.patch);
    assert!(!answer.patch_withheld && answer.profiles.is_empty());
    let made = node
        .tile_update(
            &member,
            &UpdateTile {
                dry_run: false,
                ..relabel
            },
        )
        .unwrap();
    assert!(made.patch.is_empty() && made.patch_withheld);
    assert!(made.step.is_some());
    assert!(home(&folder).contains("label: Daddy"));
}

/// A screen made fixed without variants is given one for the grid of each surface the node has attached, the deck's
/// three by two here, with its tiles in their order in the first keys; one made fixed again keeps what it had.
#[test]
fn a_screen_made_fixed_is_given_a_variant_for_each_grid() {
    let (mut node, folder) = start("fixed");
    let local = Caller::local();
    let fixed = |screen: &str| UpdateScreen {
        screen: key(screen),
        name: None,
        template: None,
        layout: Some(LayoutMode::Fixed),
        unset: Vec::new(),
        dry_run: false,
        session: None,
        description: None,
    };
    node.screen_create(
        &local,
        &CreateScreen {
            screen: Some(key("pad")),
            name: "Pad".into(),
            template: None,
            layout: Some(LayoutMode::Fixed),
            dry_run: false,
            session: None,
            description: None,
        },
    )
    .unwrap();
    let pad = node
        .screen_get(&local, &GetScreen { screen: key("pad") })
        .unwrap();
    assert_eq!(pad.layout, "fixed");

    // A screen's first variants are made around its template's slots as the node has them, so a new template and a
    // first fixed layout are asked one after the other.
    let before = home(&folder);
    let both = UpdateScreen {
        template: Some(TemplateChoice::None(false)),
        ..fixed("music")
    };
    let refused = node.screen_update(&local, &both).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("template-and-layout"));
    let unset = UpdateScreen {
        unset: vec![ScreenPart::Template],
        ..fixed("music")
    };
    let refused = node.screen_update(&local, &unset).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("template-and-layout"));
    assert_eq!(home(&folder), before);

    node.screen_update(&local, &fixed("music")).unwrap();
    let music = node
        .screen_get(
            &local,
            &GetScreen {
                screen: key("music"),
            },
        )
        .unwrap();
    let cells: Vec<Value> = (music.tiles.iter())
        .map(|tile| serde_json::to_value(&tile.cells).unwrap())
        .collect();
    assert_eq!(
        cells,
        [
            json!([{ "variant": "3x2", "row": 1, "column": 1 }]),
            json!([{ "variant": "3x2", "row": 1, "column": 2 }]),
        ]
    );
    assert_eq!(labels(&mut node)[..2], ["Tune", "Zebra"]);

    // The grid screen's own variant stays as it was written.
    let before = home(&folder);
    let made = node.screen_update(&local, &fixed("grid")).unwrap();
    assert!(made.step.is_none());
    assert_eq!(home(&folder), before);
}

/// A token's `tile.update` that makes a key switch the profile waits for a person, also when it writes the action
/// field by field, and so does one that changes whom a key that switches the profile switches to; a change of its
/// label alone does not.
#[test]
fn a_token_s_update_that_makes_a_key_switch_the_profile_waits() {
    let (mut node, _folder) = start("update-guarded");
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let token = member
        .with_token(
            "assistant",
            &Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    let switch_to = |profile: &str| {
        Some(TileContent::Action(ActionStep {
            action: "profile.switch".into(),
            with: Some(json!({ "profile": profile })),
        }))
    };
    let update = |content: Option<TileContent>, label: Option<&str>| UpdateTile {
        screen: key("grid"),
        tile: key("one"),
        content,
        label: label.map(str::to_owned),
        icon: None,
        unset: Vec::new(),
        dry_run: false,
        session: None,
        description: None,
    };
    // `one` says the time; made to switch the profile, it waits.
    let refused = node
        .tile_update(&token, &update(switch_to("leo"), None))
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("confirmation-needed"));
    // A person makes it switch to leo; the token's change of whom it switches to waits too.
    node.tile_update(&Caller::local(), &update(switch_to("leo"), None))
        .unwrap();
    let refused = node
        .tile_update(&token, &update(switch_to("family"), None))
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("confirmation-needed"));
    // Its label is the token's to change, and so is the same action written again.
    node.tile_update(&token, &update(None, Some("Leo")))
        .unwrap();
    node.tile_update(&token, &update(switch_to("leo"), None))
        .unwrap();
}

/// A tile that a private profile hides is removed by a member who may edit screens and manage public profiles alone:
/// taking it out of the profile's list of hidden tiles is part of the removal, and what the member is answered does
/// not tell of the profile.
#[test]
fn a_tile_a_private_profile_hides_is_removed_without_telling_of_it() {
    let written = WRITTEN.replace(
        "  leo:\n",
        "  dad:\n    name: Dad\n    home: music\n    visibility: private\n    screens: [{ screen: music, hidden-placements: [zebra] }]\n  leo:\n",
    );
    let folder = folder("private-hides");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let remove = |dry_run: bool| RemoveTile {
        screen: key("music"),
        tile: key("zebra"),
        dry_run,
        session: None,
        description: None,
    };
    for dry_run in [true, false] {
        let answer = node.tile_remove(&member, &remove(dry_run)).unwrap();
        let told = serde_json::to_string(&answer).unwrap();
        assert!(!names(&told, "dad"), "{told}");
        assert!(answer.patch_withheld, "{told}");
    }
    let home = home(&folder);
    assert!(!home.contains("zebra"), "{home}");
    assert!(home.contains("    screens: [\"music\"]"), "{home}");
}

/// A member who may not see a private profile is answered the same of it as of a profile there is not, by every
/// command that names a profile: what the command would do with it, and what the member may do with it, would tell
/// of it.
#[test]
fn a_private_profile_is_answered_as_one_there_is_not() {
    let written = WRITTEN.replace(
        "  leo:\n",
        "  dad: { name: Dad, home: music, visibility: private }\n  leo:\n",
    );
    let folder = folder("private-named");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let answers = |node: &mut Node, profile: &str| {
        let hide = HideTile {
            screen: key("music"),
            tile: key("tune"),
            profile: key(profile),
            dry_run: true,
            session: None,
            description: None,
        };
        let behaviour = SetBehaviour {
            behaviour: "core.next".into(),
            value: json!("none"),
            profile: Some(key(profile)),
            item_type: None,
            screen: Some(key("music")),
            tile: None,
            item: None,
            dry_run: false,
            session: None,
            description: None,
        };
        let bind = BindTile {
            screen: key("music"),
            tile: key("tune"),
            gesture: Gesture::LongPress,
            action: Binding::One(ActionStep {
                action: "profile.switch".into(),
                with: Some(json!({ "profile": profile })),
            }),
            dry_run: false,
            session: None,
            description: None,
        };
        [
            node.tile_hide_for(&member, &hide).map(|_| ()),
            node.tile_show_for(
                &member,
                &ShowTile {
                    screen: key("music"),
                    tile: key("tune"),
                    profile: key(profile),
                    dry_run: false,
                    session: None,
                    description: None,
                },
            )
            .map(|_| ()),
            node.behaviour_set(&member, &behaviour).map(|_| ()),
            node.tile_bind(&member, &bind).map(|_| ()),
        ]
        .map(|answer| {
            let refused = answer.unwrap_err();
            (
                refused.kind,
                refused.reason,
                refused.message.replace(profile, "<profile>"),
            )
        })
    };
    let private = answers(&mut node, "dad");
    let missing = answers(&mut node, "ghost");
    assert_eq!(private, missing);
    assert_eq!(private[0].1.as_deref(), Some("no-such-profile"));
    assert_eq!(home(&folder), written);
}

/// The edits of a change that reach a tile naming a profile the caller may not be told of, the renumbering of a move
/// and the variants of a screen made fixed, are answered as they are, the tile under its key: only the profile's key
/// is withheld, and no line of the patch names it. The patch of the move, which writes within the tile whose
/// behaviours are written for that profile, is withheld, as such a tile's line may show the key (D610).
#[test]
fn the_edits_of_a_change_name_a_tile_of_a_hidden_profile_by_its_key() {
    let written = WRITTEN
        .replace(
            "  leo:\n",
            "  dad: { name: Dad, home: music, visibility: private }\n  leo:\n",
        )
        .replace(
            "      zebra:",
            "      papa:\n        order: 11\n        label: Papa\n        item: { source: streaming, path: tune }\n        behaviours: { profiles: { dad: { core.next: group } } }\n      zebra:",
        );
    let folder = folder("private-renumbered");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let told = |answer: &Edited, patch_withheld: bool| {
        let told = serde_json::to_string(answer).unwrap();
        assert!(told.contains("papa") && !names(&told, "dad"), "{told}");
        assert!(
            answer.edits_withheld == 0 && answer.patch_withheld == patch_withheld,
            "{told}"
        );
    };

    // Zebra goes after tune, where there is no room before the private tile: every tile is numbered anew.
    let moved = node
        .tile_move(
            &member,
            &MoveTile {
                screen: key("music"),
                tile: key("zebra"),
                at: TilePosition::After(key("tune")),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap();
    told(&moved, true);
    assert!(home(&folder).contains("order: 30"), "{}", home(&folder));

    // The music screen made fixed is given a variant with every tile in it, this one too.
    let fixed = node
        .screen_update(
            &member,
            &UpdateScreen {
                screen: key("music"),
                name: None,
                template: None,
                layout: Some(LayoutMode::Fixed),
                unset: Vec::new(),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap();
    told(&fixed, false);
    assert!(home(&folder).contains("papa: [1,3]"), "{}", home(&folder));
}

/// A tile put at the first free key of a fixed layout whose tiles already flow to a second page takes no key of the two
/// that page: it flows with the others.
#[test]
fn a_tile_put_first_free_leaves_the_paging_keys() {
    let written = WRITTEN.replace(
        "        \"3x2\": { one: [1, 1] }\n    placements:\n      one: { order: 10, label: One, action: say.time }\n",
        "        \"3x2\": { one: [1, 1], two: [1, 2], three: [1, 3], four: [2, 1] }\n    placements:\n      one: { order: 10, label: One, action: say.time }\n      two: { order: 20, label: Two, action: say.time }\n      three: { order: 30, label: Three, action: say.time }\n      four: { order: 40, label: Four, action: say.time }\n      five: { order: 50, label: Five, action: say.time }\n",
    );
    assert_ne!(written, WRITTEN);
    let folder = folder("first-free-paged");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let time = Some(TileContent::Action(ActionStep {
        action: "say.time".into(),
        with: None,
    }));
    let mut six = add("grid", time, Some("Six"));
    six.at = Some(TilePosition::FirstFree);
    let made = node.tile_add(&Caller::local(), &six).unwrap();
    assert!(
        !(made.edits.iter()).any(|edit| format!("{edit:?}").contains("variants")),
        "{:?}",
        made.edits
    );
    let grid = node
        .screen_get(
            &Caller::local(),
            &GetScreen {
                screen: key("grid"),
            },
        )
        .unwrap();
    let six = (grid.tiles.iter())
        .find(|tile| tile.tile.as_str() == "six")
        .unwrap();
    assert!(six.cells.is_empty(), "{:?}", six.cells);
}

/// A tile that names a profile the caller may not be told of is the tile it is to every command, as `config.get` lists
/// it under its key with only the profile's key read `private` (D610): a cell it takes is taken by it, a place before
/// or after it is found, its key is in use as any other's, and a behaviour is set on it and cleared. Asked with the
/// token of a member who may not see the profile, whose steps keep what is withheld from it as C7 holds them.
#[test]
fn a_tile_that_names_a_hidden_profile_is_the_tile_it_is() {
    let written = WRITTEN
        .replace(
            "  leo:\n",
            "  dad: { name: Dad, home: music, visibility: private }\n  leo:\n",
        )
        .replace(
            "        \"3x2\": { one: [1, 1] }\n    placements:\n",
            "        \"3x2\": { one: [1, 1], papa: [1, 2] }\n    placements:\n      papa: { order: 20, label: Papa, action: say.time, behaviours: { profiles: { dad: { core.next: group } } } }\n",
        );
    assert!(written.contains("papa: [1, 2]"));
    let folder = folder("private-refused");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let token = member
        .with_token(
            "assistant",
            &Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    let time = || {
        Some(TileContent::Action(ActionStep {
            action: "say.time".into(),
            with: None,
        }))
    };
    let added = |node: &mut Node, at: Option<TilePosition>, tile: Option<&str>| {
        let mut add = add("grid", time(), Some("Time"));
        add.at = at;
        add.tile = tile.map(key);
        add.dry_run = true;
        node.tile_add(&token, &add)
    };
    let refused = |node: &mut Node, at: Option<TilePosition>, tile: Option<&str>| {
        added(node, at, tile).unwrap_err()
    };

    let taken = refused(
        &mut node,
        Some(TilePosition::Cell(GridCell {
            variant: "3x2".into(),
            row: 1,
            column: 2,
        })),
        None,
    );
    assert_eq!(taken.reason.as_deref(), Some("cell-taken"));
    assert_eq!(
        taken.message,
        "the tile 'papa' is at row 1, column 2 of the variant 3x2"
    );

    // A place after it is found; after a tile there is not, refused.
    added(&mut node, Some(TilePosition::After(key("papa"))), None).unwrap();
    let after_missing = refused(&mut node, Some(TilePosition::After(key("ghost"))), None);
    assert_eq!(after_missing.reason.as_deref(), Some("no-such-tile"));

    let key_taken = refused(&mut node, None, Some("papa"));
    assert_eq!(key_taken.reason.as_deref(), Some("key-taken"));
    assert_eq!(
        key_taken.message,
        "the screen 'grid' has a tile 'papa' already"
    );

    // A behaviour is not set on a screen or a tile there is not, which would make it blank; on the tile, it is.
    let behaviour = |node: &mut Node, screen: &str, tile: Option<&str>| {
        let set = SetBehaviour {
            behaviour: "core.next".into(),
            value: json!("none"),
            profile: None,
            item_type: None,
            screen: Some(key(screen)),
            tile: tile.map(key),
            item: None,
            dry_run: true,
            session: None,
            description: None,
        };
        let set = node.behaviour_set(&token, &set).unwrap_err();
        let clear = ClearBehaviour {
            behaviour: "core.next".into(),
            profile: None,
            item_type: None,
            screen: Some(key(screen)),
            tile: tile.map(key),
            item: None,
            dry_run: true,
            session: None,
            description: None,
        };
        let clear = node.behaviour_clear(&token, &clear).unwrap_err();
        assert_eq!((&set.reason, &set.message), (&clear.reason, &clear.message));
        set
    };
    let no_screen = behaviour(&mut node, "ghost", None);
    assert_eq!(no_screen.reason.as_deref(), Some("no-such-screen"));
    let no_screen = behaviour(&mut node, "ghost", Some("one"));
    assert_eq!(no_screen.reason.as_deref(), Some("no-such-screen"));
    let missing = behaviour(&mut node, "grid", Some("ghost"));
    assert_eq!(missing.reason.as_deref(), Some("no-such-tile"));
    let set = SetBehaviour {
        behaviour: "core.next".into(),
        value: json!("none"),
        profile: None,
        item_type: None,
        screen: Some(key("grid")),
        tile: Some(key("papa")),
        item: None,
        dry_run: false,
        session: None,
        description: None,
    };
    let made = node.behaviour_set(&token, &set).unwrap();
    assert!(made.step.is_some(), "{made:?}");
    assert!(
        home(&folder).contains("core.next: none"),
        "{}",
        home(&folder)
    );
    node.config_undo(&token, &Undo { session: None }).unwrap();
    assert_eq!(home(&folder), written);
}

/// A member's token removes a tile a private profile hides, as a person confirmed it, and takes the step back: the
/// profile's list of hidden tiles, which the removal changed without asking for the profile, comes back the same way.
#[test]
fn a_removal_of_a_tile_a_private_profile_hides_is_undone() {
    let written = WRITTEN.replace(
        "  leo:\n",
        "  dad:\n    name: Dad\n    home: music\n    visibility: private\n    screens: [{ screen: music, hidden-placements: [zebra] }]\n  leo:\n",
    );
    let folder = folder("private-hides-undone");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let token = member
        .clone()
        .with_token(
            "assistant",
            &Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    let arguments = json!({ "screen": "music", "tile": "zebra" });
    let target = node.target(&token, "tile.remove", &arguments);
    let confirmed = (token.clone().confirmed_by(&member).unwrap()).confirming(target);
    let remove = RemoveTile {
        screen: key("music"),
        tile: key("zebra"),
        dry_run: false,
        session: None,
        description: None,
    };
    node.tile_remove(&confirmed, &remove).unwrap();
    assert!(!home(&folder).contains("zebra"), "{}", home(&folder));

    node.config_undo(&token, &Undo { session: None }).unwrap();
    assert_eq!(home(&folder), written);
}

/// An address with a name and a password in it is shown as `config.get` shows it, without them: by `screen.get`, and in
/// the patch of a change, which is withheld where a line of it holds one, a dry run's too.
#[test]
fn a_password_in_an_address_is_not_shown() {
    let written = WRITTEN.replace(
        "      zebra:",
        "      radio: { order: 15, item: { source: streaming, path: \"https://user:pw@radio.example/live\" }, label: Radio }\n      zebra:",
    );
    assert_ne!(written, WRITTEN);
    let folder = folder("password-in-address");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let local = Caller::local();

    let shown = node
        .screen_get(
            &local,
            &GetScreen {
                screen: key("music"),
            },
        )
        .unwrap();
    let shown = serde_json::to_string(&shown).unwrap();
    assert!(
        shown.contains("radio.example") && !shown.contains("pw"),
        "{shown}"
    );

    let removed = node
        .tile_remove(
            &local,
            &RemoveTile {
                screen: key("music"),
                tile: key("radio"),
                dry_run: true,
                session: None,
                description: None,
            },
        )
        .unwrap();
    let told = serde_json::to_string(&removed).unwrap();
    assert!(!told.contains("pw") && removed.patch_withheld, "{told}");
    // A change that does not touch the line shows its patch.
    let relabelled = node
        .tile_update(
            &local,
            &UpdateTile {
                screen: key("music"),
                tile: key("tune"),
                content: None,
                label: Some("Tunes".into()),
                icon: None,
                unset: Vec::new(),
                dry_run: true,
                session: None,
                description: None,
            },
        )
        .unwrap();
    assert!(relabelled.patch.contains("Tunes"), "{relabelled:?}");
}

/// A screen that profiles and a mode list is removed with it taken out of their lists, a private profile's too, in
/// the same step, and the step is taken back by the member's token as the removal of a tile is; a screen that is a
/// profile's home is refused, without naming a profile the caller may not be told of.
#[test]
fn a_listed_screen_is_removed_and_undone_and_a_home_screen_is_refused() {
    let written = WRITTEN
        .replace(
            "  leo:\n    name: Leo\n    home: music\n    screens: [music, grid]\n",
            "  leo:\n    name: Leo\n    home: music\n    screens: [music, grid, { screen: extra, hidden-placements: [x] }]\n  dad:\n    name: Dad\n    home: den\n    visibility: private\n    screens: [den, extra]\n",
        )
        .replace(
            "screens:\n  music:\n",
            "modes:\n  night: { name: Night, screens: [extra, music] }\nscreens:\n  extra:\n    name: Extra\n    placements:\n      x: { order: 10, label: X, action: say.time }\n  den:\n    name: Den\n    placements:\n      y: { order: 10, label: Y, action: say.time }\n  music:\n",
        );
    assert!(written.contains("dad:") && written.contains("night:"));
    let folder = folder("screen-listed");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let token = member
        .clone()
        .with_token(
            "assistant",
            &Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    let remove = |screen: &str| RemoveScreen {
        screen: key(screen),
        dry_run: false,
        session: None,
        description: None,
    };

    // The home screen of a private profile: refused, the profile unnamed.
    let dry_run = RemoveScreen {
        dry_run: true,
        ..remove("den")
    };
    let refused = node.screen_remove(&token, &dry_run).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("screen-in-use"));
    assert_eq!(
        refused.message,
        "the screen 'den' cannot be removed: it is the home screen of a profile"
    );
    assert_eq!(home(&folder), written);

    // A screen a private profile lists: its list is edited as `config.change` edits it, which the member may not,
    // and the refusal names the list without the profile.
    let arguments = json!({ "screen": "extra" });
    let target = node.target(&token, "screen.remove", &arguments);
    let confirmed = (token.clone().confirmed_by(&member).unwrap()).confirming(target);
    for caller in [&confirmed, &member] {
        let refused = node.screen_remove(caller, &remove("extra")).unwrap_err();
        assert_eq!(
            refused.reason.as_deref(),
            Some("profile-management-needed"),
            "{refused:?}"
        );
        assert_eq!(
            refused.message,
            "'extra' is in the screens of a profile that this caller may not edit"
        );
    }
    assert_eq!(home(&folder), written);

    // Who may edit every list removes it, and the lists give it up; undone, they have it again.
    let owner = Caller::local();
    node.screen_remove(&owner, &remove("extra")).unwrap();
    let after = home(&folder);
    assert!(!after.contains("extra"), "{after}");
    assert!(after.contains(r#"screens: ["music","grid"]"#), "{after}");
    assert!(after.contains(r#"screens: ["den"]"#), "{after}");
    assert!(
        after.contains(r#"night: { name: Night, screens: ["music"] }"#),
        "{after}"
    );
    node.config_undo(&owner, &Undo { session: None }).unwrap();
    assert_eq!(home(&folder), written);
}

/// A word the configuration takes in place of a profile's key names no profile: a step `play` for `active` or
/// `household`, the favourites of `profile`, a parameter as `$profile`. A command that writes one is not refused as
/// naming a profile there is not, but by what the configuration says of it; a key of a profile there is not still is.
#[test]
fn a_word_for_a_profile_names_none() {
    let (mut node, folder) = start("words-for-profiles");
    let local = Caller::local();
    let set = |value: Value| SetBehaviour {
        behaviour: "core.gesture.long-press".into(),
        value,
        profile: None,
        item_type: None,
        screen: Some(key("music")),
        tile: Some(key("tune")),
        item: None,
        dry_run: true,
        session: None,
        description: None,
    };
    for value in [
        json!({ "do": "play", "with": { "item": "radio", "profile": "active" } }),
        json!({ "do": "play", "with": { "item": "radio", "profile": "household" } }),
        json!({ "favourites-of": "profile" }),
        json!({ "profile": "$profile" }),
    ] {
        let refused = node.behaviour_set(&local, &set(value.clone())).unwrap_err();
        assert_eq!(
            refused.reason.as_deref(),
            Some("invalid-configuration"),
            "{value}: {refused:?}"
        );
    }
    let refused = node
        .behaviour_set(
            &local,
            &set(json!({ "do": "play", "with": { "item": "radio", "profile": "nobody" } })),
        )
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("no-such-profile"));
    assert_eq!(home(&folder), WRITTEN);
}

/// A tile that a rule is started by a press on, of the household's or of a mode's, is refused with `tile-in-use`
/// and nothing is written, as `screen.remove` refuses a screen; a tile no rule is pressed on is removed.
#[test]
fn a_tile_a_rule_is_pressed_on_is_refused() {
    let written = WRITTEN.replace(
        "screens:\n  music:\n",
        "rules:\n  hush:\n    scope: household\n    when: { press: music/tune }\n    then: [{ do: volume.set, with: { percent: 20 } }]\nmodes:\n  night:\n    name: Night\n    rules:\n      quiet:\n        scope: household\n        when: { press: music/zebra }\n        then: [{ do: volume.set, with: { percent: 10 } }]\nscreens:\n  music:\n",
    );
    assert!(written.contains("hush:") && written.contains("quiet:"));
    let folder = folder("tile-pressed");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let mut node = start_in(&folder);
    let local = Caller::local();
    let remove = |tile: &str| RemoveTile {
        screen: key("music"),
        tile: key(tile),
        dry_run: false,
        session: None,
        description: None,
    };
    let refused = node.tile_remove(&local, &remove("tune")).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("tile-in-use"));
    assert_eq!(
        refused.message,
        "the tile 'tune' of the screen 'music' cannot be removed: the rule 'hush' is started by a press on it"
    );
    let refused = node.tile_remove(&local, &remove("zebra")).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("tile-in-use"));
    assert_eq!(
        refused.message,
        "the tile 'zebra' of the screen 'music' cannot be removed: the rule 'quiet' of the mode 'night' is started by a press on it"
    );
    assert_eq!(home(&folder), written);
    // A tile no rule is pressed on is removed.
    node.tile_remove(
        &local,
        &RemoveTile {
            screen: key("grid"),
            tile: key("one"),
            dry_run: true,
            session: None,
            description: None,
        },
    )
    .unwrap();
}

/// A behaviour's key that reaches a rung's map of profiles, as `profiles.dad` would reach the values a screen has for a
/// private profile, is no behaviour: it is refused as a behaviour the node does not have, word for word as one for a
/// profile there is not and as any unknown behaviour, set or cleared, and nothing is written.
#[test]
fn a_behaviour_that_reaches_a_profile_s_values_is_none() {
    let written = WRITTEN.replace(
        "  leo:\n",
        "  dad: { name: Dad, home: music, visibility: private }\n  leo:\n",
    );
    let folder = folder("behaviour-profiles");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let mut node = start_in(&folder);
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let answers = |node: &mut Node, behaviour: &str| {
        let set = SetBehaviour {
            behaviour: behaviour.into(),
            value: json!({ "core.next": "group" }),
            profile: None,
            item_type: None,
            screen: Some(key("music")),
            tile: None,
            item: None,
            dry_run: false,
            session: None,
            description: None,
        };
        let set = node.behaviour_set(&member, &set).unwrap_err();
        let clear = ClearBehaviour {
            behaviour: behaviour.into(),
            profile: None,
            item_type: None,
            screen: Some(key("music")),
            tile: None,
            item: None,
            dry_run: false,
            session: None,
            description: None,
        };
        let clear = node.behaviour_clear(&member, &clear).unwrap_err();
        [set, clear].map(|refused| {
            let reason = refused.reason.unwrap_or_default();
            (reason, refused.message.replace(behaviour, "<behaviour>"))
        })
    };
    let dad = answers(&mut node, "profiles.dad");
    assert_eq!(
        dad[0],
        (
            "no-such-behaviour".to_owned(),
            "there is no behaviour '<behaviour>'".to_owned()
        )
    );
    assert_eq!(dad, answers(&mut node, "profiles.ghost"));
    assert_eq!(dad, answers(&mut node, "profiles.leo"));
    assert_eq!(dad, answers(&mut node, "core.nonsense"));
    assert_eq!(home(&folder), written);
}

/// A token's key that runs a scene waits for a person where the scene, or a scene it runs, switches the profile, as a
/// key that switches it itself does (ADR 0023, F-MCP-7); a scene that does nothing guarded is bound at once.
#[test]
fn a_token_s_key_that_runs_a_guarded_scene_waits() {
    let written = WRITTEN.replace(
        "screens:\n  music:\n",
        "scenes:\n  evening:\n    steps:\n      - { do: volume.set, with: { percent: 20 } }\n      - { do: profile.switch, with: { profile: leo } }\n  outer:\n    steps: [{ do: scene.run, with: { scene: evening } }]\n  calm:\n    steps: [{ do: volume.set, with: { percent: 10 } }]\nscreens:\n  music:\n",
    );
    let folder = folder("guarded-scene");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let mut node = start_in(&folder);
    let everyone = ["family", "leo"].map(key).into_iter().collect();
    let member = Caller::user("ada", Role::Member, None, BTreeSet::new(), everyone).unwrap();
    let token = member
        .with_token(
            "assistant",
            &Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    let bind = |scene: &str| BindTile {
        screen: key("music"),
        tile: key("zebra"),
        gesture: Gesture::Press,
        action: Binding::One(ActionStep {
            action: "scene.run".into(),
            with: Some(json!({ "scene": scene })),
        }),
        dry_run: false,
        session: None,
        description: None,
    };
    for scene in ["evening", "outer"] {
        let refused = node.tile_bind(&token, &bind(scene)).unwrap_err();
        assert_eq!(
            refused.reason.as_deref(),
            Some("confirmation-needed"),
            "{scene}: {refused:?}"
        );
    }
    assert_eq!(home(&folder), written);
    let made = node.tile_bind(&token, &bind("calm")).unwrap();
    assert!(made.step.is_some(), "{made:?}");
}

/// `config.undo` of a removal of a screen asks for the lists it gives the screen back to as `config.change` would:
/// once the profile whose list held it is private, a member who manages public profiles cannot take the removal back,
/// and the refusal says why; nothing is written.
#[test]
fn the_undo_of_a_removal_edits_the_lists_as_config_change_does() {
    use jukelet_api::config::{Change, Edit};
    let written = WRITTEN.replace(
        "    screens: [music, grid]\n",
        "    screens: [music, grid, extra]\n",
    );
    let written = written.replace(
        "screens:\n  music:\n",
        "screens:\n  extra:\n    name: Extra\n    placements:\n      x: { order: 10, label: X, action: say.time }\n  music:\n",
    );
    let folder = folder("screen-undo-lists");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let mut node = start_in(&folder);
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let removed = node
        .screen_remove(
            &member,
            &RemoveScreen {
                screen: key("extra"),
                dry_run: false,
                session: None,
                description: None,
            },
        )
        .unwrap();
    assert!(removed.step.is_some(), "{removed:?}");
    let set = |path: &[&str], value: Value| Edit::Set {
        path: path.iter().map(|part| (*part).to_owned()).collect(),
        value,
    };
    node.change_configuration(
        &Caller::local(),
        &Change {
            edits: vec![
                set(
                    &["stations", "demo", "selectable-profiles"],
                    json!(["family"]),
                ),
                set(&["profiles", "leo", "visibility"], json!("private")),
            ],
            session: None,
            description: None,
        },
    )
    .unwrap();
    let before = home(&folder);
    let refused = node
        .config_undo(&member, &Undo { session: None })
        .unwrap_err();
    assert_eq!(
        refused.reason.as_deref(),
        Some("profile-management-needed"),
        "{refused:?}"
    );
    assert_eq!(home(&folder), before);
}

/// A label is a text the household chose: one that is the key of a profile the caller may not be told of names nobody
/// (D610), so a change with it is answered as with any other label, its patch shown, and tells nothing of the profile.
#[test]
fn a_label_that_is_a_hidden_profile_s_key_tells_nothing() {
    let written = WRITTEN.replace(
        "  leo:\n",
        "  dad: { name: Dad, home: music, visibility: private }\n  leo:\n",
    );
    let folder = folder("label-of-a-profile");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let mut node = start_in(&folder);
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let answered = |node: &mut Node, label: &str| {
        let mut command = add("music", at_source("tune"), Some(label));
        command.tile = Some(key("kx"));
        command.dry_run = true;
        serde_json::to_string(&node.tile_add(&member, &command).unwrap()).unwrap()
    };
    let (dad, other) = (answered(&mut node, "dad"), answered(&mut node, "zzz"));
    assert!(dad.contains("label: dad"), "{dad}");
    assert_eq!(dad.replace("dad", "zzz"), other);
    assert_eq!(home(&folder), written);
}

/// What a gesture does as it runs is judged, not only the steps written: a tile that switches the profile but whose
/// press goes back reaches the switch again when the press is unbound or bound to `tile.default`, and a token's call
/// that does either waits for a person (ADR 0023, F-MCP-7); a binding after which no gesture reaches anything guarded
/// it did not is made at once.
#[test]
fn a_token_s_call_that_lets_a_gesture_reach_a_guarded_action_waits() {
    let written = WRITTEN.replace(
        "      zebra:",
        "      sw:\n        order: 15\n        label: Sw\n        action: profile.switch\n        with: { profile: leo }\n        gestures: { press: { action: nav.back } }\n      zebra:",
    );
    let folder = folder("gesture-reaches");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let mut node = start_in(&folder);
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let token = member
        .with_token(
            "assistant",
            &Grants::of_token(
                &[Scope::Read, Scope::Control, Scope::Administration],
                None,
                &BTreeSet::new(),
            ),
        )
        .unwrap();
    let bind = |gesture: Gesture, action: &str| BindTile {
        screen: key("music"),
        tile: key("sw"),
        gesture,
        action: Binding::Steps(vec![ActionStep {
            action: action.into(),
            with: None,
        }]),
        dry_run: false,
        session: None,
        description: None,
    };
    let unbind = UnbindTile {
        screen: key("music"),
        tile: key("sw"),
        gesture: Gesture::Press,
        dry_run: false,
        session: None,
        description: None,
    };
    let refused = node.tile_unbind(&token, &unbind).unwrap_err();
    assert_eq!(
        refused.reason.as_deref(),
        Some("confirmation-needed"),
        "{refused:?}"
    );
    let refused = node
        .tile_bind(&token, &bind(Gesture::Press, "tile.default"))
        .unwrap_err();
    assert_eq!(
        refused.reason.as_deref(),
        Some("confirmation-needed"),
        "{refused:?}"
    );
    assert_eq!(home(&folder), written);
    // A long press now does what the press does, going back; bound to `say.time` it reaches nothing guarded.
    let made = node
        .tile_bind(&token, &bind(Gesture::LongPress, "say.time"))
        .unwrap();
    assert!(made.step.is_some(), "{made:?}");
}

/// A change in a document whose name names a profile the caller may not be told of shows the document as
/// `[withheld]` in its patch's headers, as `config.get`'s origins show it; to the owner it shows `dad.yaml`.
#[test]
fn a_document_named_after_a_hidden_profile_is_withheld_in_the_patch() {
    let written = WRITTEN.replace(
        "  leo:\n",
        "  dad: { name: Dad, home: music, visibility: private }\n  leo:\n",
    );
    let folder = folder("document-of-a-profile");
    std::fs::write(folder.join("home.yaml"), &written).unwrap();
    let dads = "schema: 1\nscreens:\n  den:\n    name: Den\n    placements:\n      y: { order: 10, label: Y, action: say.time }\n";
    std::fs::write(folder.join("dad.yaml"), dads).unwrap();
    let mut node = start_in(&folder);
    let member = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        ["family", "leo"].map(key).into_iter().collect(),
    )
    .unwrap();
    let relabel = UpdateTile {
        screen: key("den"),
        tile: key("y"),
        content: None,
        label: Some("Z".into()),
        icon: None,
        unset: Vec::new(),
        dry_run: true,
        session: None,
        description: None,
    };
    let shown = node.tile_update(&member, &relabel).unwrap();
    assert!(
        shown
            .patch
            .starts_with("--- a/[withheld]\n+++ b/[withheld]\n"),
        "{}",
        shown.patch
    );
    assert!(
        !names(&shown.patch, "dad") && shown.patch.contains("label: Z"),
        "{}",
        shown.patch
    );
    let seen = node.tile_update(&Caller::local(), &relabel).unwrap();
    assert!(
        seen.patch.starts_with("--- a/dad.yaml\n+++ b/dad.yaml\n"),
        "{}",
        seen.patch
    );
    assert_eq!(shown.patch.replace("[withheld]", "dad.yaml"), seen.patch);
}
