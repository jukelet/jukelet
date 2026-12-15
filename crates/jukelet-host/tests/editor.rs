//! Changes through the API are written into the household's own documents, in place, as steps of a history that
//! takes them back (ADR 0044, S-25): the change is applied as a whole or not at all, what a person wrote around it
//! stays, and each step is a patch beside the documents.

mod common;

use common::*;
use jukelet_api::audit::Who;
use jukelet_api::config::{
    Change, Edit, History, HistoryDelete, Restore, Revert, Step, StepKind, Undo,
};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_domain::tile::Live;
use jukelet_host::caller::Caller;
use jukelet_host::config::Layers;
use jukelet_host::config::editor::Editor;
use jukelet_host::config::journal::{self, Entry, Journal};
use jukelet_host::node::{Author, Node};
use jukelet_host::server::{Server, Tick};
use jukelet_plugin_simulators::VirtualSurface;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn set(path: &[&str], value: Value) -> Edit {
    Edit::Set {
        path: path.iter().map(|key| (*key).into()).collect(),
        value,
    }
}

fn change(edits: &[Edit]) -> Change {
    Change {
        edits: edits.to_vec(),
        session: None,
        description: None,
    }
}

fn author(how: StepKind) -> Author {
    Author {
        who: Some(Who::Local),
        how,
        session: None,
        description: None,
        references: Vec::new(),
    }
}

const RADIO: [&str; 5] = ["screens", "stories", "placements", "radio", "label"];
const ALBUM: [&str; 5] = ["screens", "stories", "placements", "album", "label"];

/// The household of the tests, as a person wrote it, with a comment.
fn written() -> String {
    format!("# The family's jukebox.{HOUSEHOLD}")
}

/// A folder of a test with the household in `home.yaml`.
fn folder(name: &str, household: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("editor")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), household).unwrap();
    folder
}

fn home_yaml(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("home.yaml")).unwrap()
}

/// A node that runs the household of a folder, with its plugins and what changes its documents.
struct Running {
    node: Node,
    plugins: Simulators,
    editor: Editor,
    folder: PathBuf,
    surface: Rc<RefCell<VirtualSurface>>,
}

fn running(name: &str, household: &str) -> Running {
    let folder = folder(name, household);
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_events();
    let surface = plugins.surface.borrow().clone().unwrap();
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    Running {
        node,
        plugins,
        editor,
        folder,
        surface,
    }
}

impl Running {
    fn change(&mut self, edits: &[Edit]) -> Result<Layers, Error> {
        let made = self.editor.change(
            &mut self.node,
            &self.plugins,
            &change(edits),
            author(StepKind::Change),
        );
        made.map(|(layers, _)| layers)
    }

    fn steps(&self) -> Vec<Step> {
        let kept = self.node.config().configuration_history;
        self.editor.history(kept, None).unwrap().steps
    }

    fn kinds(&self) -> Vec<StepKind> {
        self.steps().iter().map(|step| step.how).collect()
    }

    /// What the second key of the deck shows: the radio's tile.
    fn radio(&self) -> Option<jukelet_plugin_api::surface::Image> {
        self.surface.borrow().image("deck", 0, 1).cloned()
    }

    /// Gives the node what changes its documents, for what the node's API does with it.
    fn kept(self) -> (Node, PathBuf, Rc<RefCell<VirtualSurface>>) {
        let Running {
            mut node,
            plugins,
            editor,
            folder,
            surface,
        } = self;
        node.set_configuration(Box::new(Kept { editor, plugins }));
        (node, folder, surface)
    }
}

/// S-25, third point, as ADR 0044 has it: a change from the panel is written into the household's document that says
/// the value, and only that value changes; the comment a person wrote stays, and the step is in the history.
#[test]
fn a_change_is_written_into_the_household_s_document_and_kept_as_a_step() {
    let mut home = running("change", &written());
    let layers = home
        .change(&[set(&RADIO, json!("Trójka"))])
        .expect("the change is made");

    assert_eq!(home.radio(), drawn(None, "Trójka", Live::Idle));
    let now = home_yaml(&home.folder);
    assert_eq!(
        now,
        written().replace(r#"label: "Radio""#, "label: Trójka"),
        "only the value changed"
    );
    // What was written is what a node reads at its next start, and what the change returned.
    assert_eq!(Layers::read(&home.folder).unwrap(), layers);
    assert_eq!(layers.config().as_ref(), Ok(home.node.config()));

    // The history begins where the node first kept it, and the change is its step, a patch of the document.
    assert_eq!(home.kinds(), [StepKind::Start, StepKind::Change]);
    let step = &home.steps()[1];
    assert_eq!(step.paths, [RADIO.map(String::from).to_vec()]);
    assert_eq!(step.who, Some(Who::Local));
    assert!(
        step.patch.starts_with("--- a/home.yaml\n+++ b/home.yaml\n"),
        "{}",
        step.patch
    );
    assert!(step.patch.contains(
        r#"-      radio: { order: 20, item: { source: catalogue, path: trojka }, label: "Radio" }"#
    ));
    let kept = home
        .folder
        .join(".jukelet/history")
        .join(format!("{}.patch", step.id));
    assert!(std::fs::read_to_string(kept).unwrap().contains(&step.patch));
    assert_eq!(
        std::fs::read_to_string(home.folder.join(".jukelet/last/home.yaml")).unwrap(),
        now
    );
    // The history is passed over where the documents are read.
    assert_eq!(
        Layers::read(&home.folder)
            .unwrap()
            .household_documents()
            .len(),
        1
    );
}

#[test]
fn a_change_that_is_not_valid_or_cannot_be_applied_changes_nothing() {
    let mut home = running("refused", &written());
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
            .contains("profiles.family.home: there is no screen 'nowhere'"),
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

    assert_eq!(home_yaml(&home.folder), written(), "nothing was written");
    assert_eq!(home.kinds(), [StepKind::Start], "and nothing recorded");
    let left: Vec<_> = std::fs::read_dir(home.folder.join(".jukelet/history"))
        .unwrap()
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().ends_with(".patch"))
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(
        left,
        [] as [std::ffi::OsString; 0],
        "nor left beside its place"
    );
    assert_eq!(
        home.surface.borrow().received("deck"),
        sent,
        "nothing was redrawn after all"
    );
    assert_eq!(home.radio(), drawn(None, "Radio", Live::Idle));
}

/// Documents that cannot be written are found before the node is asked: nothing changes, not for a moment.
#[cfg(unix)]
#[test]
fn a_change_that_cannot_be_kept_is_not_made() {
    use std::os::unix::fs::PermissionsExt;

    let mut home = running("unkept", &written());
    let history = home.folder.join(".jukelet/history");
    std::fs::set_permissions(&history, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(history.join("probe"), "").is_ok() {
        // Whoever runs this test may write everywhere, as root does; there is nothing to try then.
        return;
    }
    let before = home.node.config().clone();
    let sent = home.surface.borrow().received("deck");
    let refused = home.change(&[set(&RADIO, json!("Trójka"))]).unwrap_err();
    std::fs::set_permissions(&history, std::fs::Permissions::from_mode(0o755)).unwrap();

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
    assert_eq!(home.surface.borrow().received("deck"), sent);
    assert_eq!(home.node.take_events(), []);
    assert_eq!(home_yaml(&home.folder), written());
}

/// "Undo" takes back the last step and, again, the one before; a restore brings the documents back to what they were
/// before a step, through every later one, undos included; each is a step of its own.
#[test]
fn steps_are_undone_reverted_and_restored() {
    let mut home = running("undo", &written());
    home.change(&[set(&RADIO, json!("Trójka"))]).unwrap();
    home.change(&[set(&ALBUM, json!("Album"))]).unwrap();
    let after_both = home_yaml(&home.folder);
    let (mut node, folder, _) = home.kept();
    let local = Caller::local();
    let steps = |node: &mut Node| {
        node.config_history(&local, &History { after: None })
            .unwrap()
            .steps
    };
    let ids: Vec<String> = steps(&mut node)
        .iter()
        .map(|step| step.id.clone())
        .collect();

    // Another caller has no step of its own to undo: an undo takes back only the caller's own steps.
    let other = Caller::user(
        "ada",
        jukelet_host::caller::Role::Administrator,
        None,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let refused = node
        .config_undo(&other, &Undo { session: None })
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("nothing-to-undo"));

    let undone = node.config_undo(&local, &Undo { session: None }).unwrap();
    assert_eq!(undone, ids[2]);
    assert!(!home_yaml(&folder).contains("Album"));
    let undone = node.config_undo(&local, &Undo { session: None }).unwrap();
    assert_eq!(
        undone, ids[1],
        "an undo is passed over, and the step before is taken back"
    );
    assert_eq!(home_yaml(&folder), written());
    let last = steps(&mut node).pop().unwrap();
    assert_eq!(
        (last.how, last.takes_back),
        (StepKind::Undo, vec![ids[1].clone()])
    );
    // Nothing is left to undo.
    let none = node
        .config_undo(&local, &Undo { session: None })
        .unwrap_err();
    assert_eq!(none.reason.as_deref(), Some("nothing-to-undo"));

    // A revert takes one step back: the undo of the radio's label, which brings it again.
    let undo_of_radio = steps(&mut node).pop().unwrap().id;
    node.config_revert(
        &local,
        &Revert {
            step: undo_of_radio,
        },
    )
    .unwrap();
    assert!(home_yaml(&folder).contains("label: Trójka"));
    assert!(!home_yaml(&folder).contains("Album"));

    // A restore before the second step brings back what was there before it: the radio's label without the album's.
    node.config_restore(
        &local,
        &Restore {
            before: ids[2].clone(),
        },
    )
    .unwrap();
    assert!(home_yaml(&folder).contains("label: Trójka"));
    // And before the first, the household as it was written.
    node.config_restore(
        &local,
        &Restore {
            before: ids[1].clone(),
        },
    )
    .unwrap();
    assert_eq!(home_yaml(&folder), written());
    // Nothing before the start of the history.
    let refused = node
        .config_restore(
            &local,
            &Restore {
                before: ids[0].clone(),
            },
        )
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("history-begins"));
    let unknown = node
        .config_revert(
            &local,
            &Revert {
                step: "chg_nothing".into(),
            },
        )
        .unwrap_err();
    assert_eq!(unknown.reason.as_deref(), Some("no-such-step"));
    let _ = after_both;
}

/// A person's edit that leaves a document that cannot be read is taken back by the household's administrator, who is
/// shown every profile: nothing withheld from the caller needs the documents read first. A member, from whom something
/// may be withheld, is refused a step meanwhile, without being told what the documents say.
#[test]
fn an_administrator_reverts_an_edit_that_broke_a_document() {
    let (mut node, folder, _) = running("revert-broken", &written()).kept();
    let administrator = Caller::user(
        "ada",
        jukelet_host::caller::Role::Administrator,
        None,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let local = Caller::local();
    std::fs::write(
        folder.join("home.yaml"),
        format!("{}\nscreens: [unclosed\n", written()),
    )
    .unwrap();
    // The next step records the person's edit as one of its own first; this one fails on what it cannot read.
    let label = set(&["screens", "stories", "name"], json!("Bedtime"));
    let _ = node.change_configuration(&local, &change(&[label]));
    let history = node
        .config_history(&local, &History { after: None })
        .unwrap();
    let broken = history.steps.last().unwrap().id.clone();
    // A member, from whom a private profile may be withheld, is refused a step while the documents cannot be read, and
    // is not told what they say.
    let member = Caller::user(
        "bob",
        jukelet_host::caller::Role::Member,
        None,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let label = set(&["screens", "stories", "name"], json!("Bedtime"));
    let refused = node
        .change_configuration(&member, &change(&[label]))
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("unreadable-configuration"));
    assert_eq!(
        refused.message,
        "the household's documents cannot be read as they are written, so what of them you are not shown cannot be \
         kept; someone who is shown every profile can mend them"
    );
    node.config_revert(&administrator, &Revert { step: broken })
        .unwrap();
    assert_eq!(home_yaml(&folder), written());
}

/// A person's edit is a step of its own, and a step whose lines a person changed since is not taken back.
#[test]
fn a_step_whose_lines_were_changed_since_is_not_taken_back() {
    let mut home = running("conflict", &written());
    home.change(&[set(&RADIO, json!("Trójka"))]).unwrap();
    let edited = home_yaml(&home.folder).replace("label: Trójka", "label: Jedynka");
    std::fs::write(home.folder.join("home.yaml"), &edited).unwrap();
    let noticed = home.editor.noticed_on_disk(true).unwrap();
    assert!(noticed.unwrap().contains("recorded as the step"));
    assert_eq!(
        home.kinds(),
        [StepKind::Start, StepKind::Change, StepKind::File]
    );
    let step = home.steps()[1].id.clone();
    let refused = home
        .editor
        .take_back(
            &mut home.node,
            &home.plugins,
            &jukelet_host::node::TakeBack::One(step.clone()),
            author(StepKind::Revert),
        )
        .unwrap_err();
    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (ErrorKind::Conflict, Some("changed-since"))
    );
    assert!(refused.message.contains(&step), "{}", refused.message);
    assert_eq!(home_yaml(&home.folder), edited);
}

/// `household.configuration-history: false`: no step is kept, and "undo" takes back what was done since the start
/// only; a revert is refused. Switching it off is the last step kept.
#[test]
fn without_the_history_only_the_steps_since_the_start_are_undone() {
    let mut home = running("no-history", &written());
    home.change(&[set(&["household", "configuration-history"], json!(false))])
        .unwrap();
    assert_eq!(home.kinds(), [StepKind::Start, StepKind::Change]);
    assert!(!home.folder.join(".jukelet/last").exists());
    home.change(&[set(&RADIO, json!("Trójka"))]).unwrap();
    let kept = journal::Journal::of(&home.folder).entries().unwrap();
    assert_eq!(kept.len(), 2, "the step is not kept");
    let listed = home.editor.history(false, None).unwrap();
    assert!(!listed.kept);
    assert_eq!(listed.steps.len(), 3, "and is remembered");
    // Two steps in one millisecond, neither kept, still have identifiers of their own.
    home.change(&[set(&ALBUM, json!("Album"))]).unwrap();
    home.change(&[set(&ALBUM, json!("Another"))]).unwrap();
    let ids: std::collections::BTreeSet<String> = (home.editor.history(false, None).unwrap().steps)
        .into_iter()
        .map(|step| step.id)
        .collect();
    assert_eq!(ids.len(), 5);

    let (mut node, folder, _) = home.kept();
    let local = Caller::local();
    for _ in 0..3 {
        node.config_undo(&local, &Undo { session: None }).unwrap();
    }
    assert!(!home_yaml(&folder).contains("Trójka"));
    assert!(!home_yaml(&folder).contains("Album"));
    let refused = node
        .config_revert(
            &local,
            &Revert {
                step: kept[1].id.clone(),
            },
        )
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("no-history"));
    // What is kept stays until it is deleted.
    node.config_history_delete(&local, &HistoryDelete {})
        .unwrap();
    assert!(Journal::of(&folder).entries().unwrap().is_empty());
}

/// A step that a power cut cut off is finished at the start when every document is as it leaves them, and undone
/// otherwise.
#[test]
fn a_step_cut_off_is_finished_or_undone_at_the_start() {
    let folder = folder("cut-off", &written());
    std::fs::write(folder.join("rules.yaml"), "schema: 1\nrules: {}\n").unwrap();
    let mut editor = Editor::new(&folder);
    editor.start(true).unwrap();
    let journal = Journal::of(&folder);
    let before = journal.last().unwrap().unwrap();
    let mut after = before.clone();
    after.insert(
        "home.yaml".into(),
        written().replace(r#""Radio""#, "Trójka"),
    );
    after.insert("rules.yaml".into(), "schema: 1\nrules: { }\n".into());
    let begun = |id: &str| Entry {
        id: id.into(),
        at: "2026-12-13T21:00:00Z".into(),
        who: None,
        how: StepKind::Change,
        session: None,
        description: None,
        takes_back: Vec::new(),
        paths: Vec::new(),
        references: Vec::new(),
        patch: journal::diff(&before, &after),
        done: false,
    };

    // Cut off after the first of two documents: undone.
    journal
        .write(&begun("chg_0zzzzzzzzzzzzzzzzzzzzzzzzz"))
        .unwrap();
    std::fs::write(folder.join("home.yaml"), &after[Path::new("home.yaml")]).unwrap();
    let said = editor.start(true).unwrap();
    assert!(said[0].ends_with("was cut off and is undone"), "{said:?}");
    assert_eq!(home_yaml(&folder), written());
    assert_eq!(journal.entries().unwrap().len(), 1);

    // Cut off after both: finished.
    journal
        .write(&begun("chg_0zzzzzzzzzzzzzzzzzzzzzzzzz"))
        .unwrap();
    for (path, text) in &after {
        std::fs::write(folder.join(path), text).unwrap();
    }
    let said = editor.start(true).unwrap();
    assert!(said[0].ends_with("cut off, was finished"), "{said:?}");
    assert_eq!(journal.last().unwrap(), Some(after));
    assert!(journal.entries().unwrap().iter().all(|entry| entry.done));
}

/// The file in which an earlier version kept what was changed through the API is written into the documents as a step
/// of the node, and removed.
#[test]
fn the_managed_layer_of_an_earlier_version_is_written_into_the_documents() {
    let folder = folder("fold-in", &written());
    let old = folder.join(".state/managed.yaml");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(
        &old,
        "schema: 1\nscreens:\n  stories:\n    placements:\n      radio:\n        label: \"Trójka\"\n\
         profiles:\n  kids: { name: Kids, home: stories }\n  family: {}\n",
    )
    .unwrap();
    let family = |folder: &Path| {
        let layers = Layers::read(folder).unwrap();
        layers.effective().unwrap().document()["profiles"]["family"].clone()
    };
    let before = family(&folder);
    let mut editor = Editor::new(&folder);
    editor.start(true).unwrap();
    let said = editor.fold_in(&old, |_| Ok(())).unwrap();
    assert!(
        said.unwrap()
            .contains("was written into the household's documents")
    );
    assert!(!old.exists());
    let config = Layers::read(&folder).unwrap().config().unwrap();
    assert!(config.profiles.keys().any(|key| key.to_string() == "kids"));
    let now = home_yaml(&folder);
    assert!(now.starts_with("# The family's jukebox."), "{now}");
    assert!(now.contains("label: Trójka"), "{now}");
    // An empty map changed nothing of what it was merged into, and takes nothing out.
    assert_eq!(family(&folder), before);
    let steps = editor.history(true, None).unwrap().steps;
    assert_eq!(steps.last().unwrap().how, StepKind::Node);
    // There is nothing to bring in a second time.
    assert_eq!(editor.fold_in(&old, |_| Ok(())).unwrap(), None);
}

#[test]
fn the_api_changes_the_configuration_and_keeps_its_history() {
    let folder = folder("api", &written());
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let said = |problems: Vec<_>| problems.iter().map(ToString::to_string).collect::<Vec<_>>();
        let layers = Layers::read(&folder).map_err(said)?;
        let plugins = Simulators::default();
        let mut node = Node::start(&layers.config().map_err(said)?, &plugins, None)?;
        let mut editor = Editor::new(&folder);
        editor.start(true).map_err(|error| vec![error.message])?;
        node.set_configuration(Box::new(Kept { editor, plugins }));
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
    // Nothing overrides a pack or a default.
    assert_eq!(
        get(at, "/api/v1/queries/config.overrides").json(),
        json!({ "overrides": [] })
    );

    let change = json!({
        "edits": [{ "set": { "path": RADIO, "value": "Trójka" } }],
        "session": "panel-1",
        "description": "renamed the radio",
    });
    let made = post(at, "/api/v1/commands/config.change", change);
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    assert_eq!(label(at), "Trójka");
    let history = get(at, "/api/v1/queries/config.history").json();
    // The configuration is read as it is now, by section, with the step that made it so.
    let current = get(at, "/api/v1/queries/config.get?section=screens").json();
    assert_eq!(
        current["configuration"]["screens"]["stories"]["placements"]["radio"]["label"],
        "Trójka"
    );
    assert_eq!(current["step"], history["steps"][1]["id"]);
    let unknown = get(at, "/api/v1/queries/config.get?section=screen");
    assert_eq!(unknown.status, 400);
    assert_eq!(unknown.json()["reason"], "no-such-section");
    assert_eq!(history["kept"], true);
    let step = &history["steps"][1];
    assert_eq!(
        (
            step["how"].clone(),
            step["session"].clone(),
            step["description"].clone()
        ),
        (
            json!("change"),
            json!("panel-1"),
            json!("renamed the radio")
        )
    );
    assert_eq!(step["who"], json!({ "kind": "local" }));

    let undone = post(
        at,
        "/api/v1/commands/config.undo",
        json!({ "session": "panel-1" }),
    );
    assert_eq!(
        undone.status,
        200,
        "{}",
        String::from_utf8_lossy(&undone.body)
    );
    assert_eq!(undone.json(), step["id"]);
    assert_eq!(label(at), "Radio");

    // A change that is not valid is refused with what is wrong, and changes nothing.
    let broken = json!({ "edits": [
        { "set": { "path": ["profiles", "family", "home"], "value": "nowhere" } },
    ] });
    let refused = post(at, "/api/v1/commands/config.change", broken);
    assert_eq!(refused.status, 400);
    assert_eq!(refused.json()["reason"], "invalid-configuration");
    let unknown = post(
        at,
        "/api/v1/commands/config.revert",
        json!({ "step": "chg_nothing" }),
    );
    assert_eq!(unknown.json()["reason"], "no-such-step");

    let deleted = post(at, "/api/v1/commands/config.history-delete", json!({}));
    assert_eq!(
        deleted.status,
        200,
        "{}",
        String::from_utf8_lossy(&deleted.body)
    );
    let history = get(at, "/api/v1/queries/config.history").json();
    assert_eq!(history["steps"].as_array().unwrap().len(), 1);
    assert_eq!(history["steps"][0]["how"], "start");
}

#[test]
fn a_node_without_files_refuses_changes() {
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
        get(at, "/api/v1/queries/config.get"),
        get(at, "/api/v1/queries/config.history"),
        post(at, "/api/v1/commands/config.undo", json!({})),
    ] {
        assert_eq!(refused.status, 503);
        assert_eq!(refused.json()["kind"], "unavailable");
        assert_eq!(refused.json()["reason"], "no-configuration-files");
    }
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
/// placement, written into the household's document that has the screen.
#[test]
fn an_item_pinned_from_exploration_is_a_placement_in_the_household_s_document() {
    let folder = folder("pin", EXPLORING);
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let surface = plugins.surface.borrow().clone().unwrap();
    let editor = Editor::new(&folder);
    node.set_configuration(Box::new(Kept { editor, plugins }));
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
    let name = fire.to_string().replacen("itm_", "pinned-", 1);
    let written = home_yaml(&folder);
    assert!(
        written.starts_with(EXPLORING),
        "the rest is as it was: {written}"
    );
    assert!(
        written.ends_with(&format!(
            "      {name}:\n        item:\n          source: catalogue\n          path: sam/1\n        order: 30\n"
        )) || written.contains(&format!("      {name}:")),
        "{written}"
    );
    let read = Layers::read(&folder).unwrap().config().unwrap();
    assert_eq!(&read, node.config());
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
    assert_eq!(home_yaml(&folder), written);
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
    let folder = folder("pin-twice", EXPLORING);
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let surface = plugins.surface.borrow().clone().unwrap();
    let editor = Editor::new(&folder);
    node.set_configuration(Box::new(Kept { editor, plugins }));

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

/// The household of `config.get`: a private profile that a rule names, a request with a header that grants access and
/// one that names a secret, and an integration whose settings hold a password and an address with one.
fn household_with_secrets() -> String {
    let mut household = written().replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  ola: { name: Ola, home: stories, visibility: private }\n",
    );
    household.push_str(
        r#"http-requests:
  lights-off:
    method: POST
    url: "https://hub.example/api/webhook/lights?token=made-up-0123456789"
    headers:
      Authorization: "Bearer made-up-0123456789"
      X-Api-Key: { secret: hub-key }
rules:
  ola-quiet:
    scope: { profile: ola }
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }
"#,
    );
    household
}

/// `config.get` answers the merge of the layers with where each value is written, the revision of the documents and the
/// step that left them so; a caller is shown the sections it may edit, nothing of a profile it may not be told of, and
/// nothing that grants access.
#[test]
fn the_configuration_is_read_with_its_origins_and_without_what_grants_access() {
    use jukelet_api::config::Get;
    use jukelet_api::token::Scope;
    use jukelet_host::caller::{Grants, Role};
    use std::collections::BTreeSet;

    let mut home = running("get", &household_with_secrets());
    home.change(&[set(&RADIO, json!("Trójka"))]).unwrap();
    let last = home.steps().last().unwrap().id.clone();
    let (mut node, folder, _) = home.kept();
    let local = Caller::local();
    let whole = node.config_get(&local, &Get::default()).unwrap();

    // The whole configuration, as written, with the value just changed; the step that changed it left the documents.
    let configuration = &whole.configuration;
    assert_eq!(
        configuration["screens"]["stories"]["placements"]["radio"]["label"],
        "Trójka"
    );
    assert_eq!(configuration["profiles"]["ola"]["name"], "Ola");
    assert_eq!(whole.step.as_deref(), Some(last.as_str()));
    assert_eq!(whole.revision.len(), 32);
    let radio = (whole.origins.iter())
        .find(|origin| origin.path == RADIO.map(String::from))
        .expect("the label has an origin");
    assert_eq!(radio.layer, "files");
    assert!(radio.document.ends_with("home.yaml"), "{}", radio.document);
    assert!(radio.line.is_some());
    // The rule templates the release brings are written in its defaults.
    assert!(
        (whole.origins.iter())
            .any(|origin| origin.path[0] == "rule-templates" && origin.layer == "defaults")
    );
    // Of the request, what grants access is withheld and said, and what names a secret is shown.
    let request = &configuration["http-requests"]["lights-off"];
    assert_eq!(request["headers"]["Authorization"], "[secret]");
    assert_eq!(
        request["headers"]["X-Api-Key"],
        json!({ "secret": "hub-key" })
    );
    assert_eq!(request["url"], "https://hub.example/api/webhook/lights?…");
    let withheld: Vec<String> = (whole.withheld.iter()).map(|path| path.join(".")).collect();
    assert_eq!(
        withheld,
        [
            "http-requests.lights-off.headers.Authorization",
            "http-requests.lights-off.url"
        ]
    );
    // Nothing of the secrets is in the answer as the API writes it.
    let answered = serde_json::to_string(&whole).unwrap();
    assert!(!answered.contains("made-up-0123456789"), "{answered}");

    // A person's edit of the file changes the revision, and is no step until the node applies it.
    let text = home_yaml(&folder).replace("name: Stories", "name: Tales");
    std::fs::write(folder.join("home.yaml"), text).unwrap();
    let edited = node.config_get(&local, &Get::default()).unwrap();
    assert_ne!(edited.revision, whole.revision);
    assert_eq!(edited.step, None);
    assert_eq!(edited.configuration["screens"]["stories"]["name"], "Tales");

    // One section, as `config.schema` takes it.
    let screens = Get {
        section: Some("screens".into()),
    };
    let section = node.config_get(&local, &screens).unwrap();
    assert_eq!(
        section.configuration.keys().collect::<Vec<_>>(),
        ["screens"]
    );
    assert!(
        section
            .origins
            .iter()
            .all(|origin| origin.path[0] == "screens")
    );
    let unknown = Get {
        section: Some("screen".into()),
    };
    let refused = node.config_get(&local, &unknown).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("no-such-section"));
    assert!(refused.message.contains("screens"), "{}", refused.message);

    // A member is shown what it may edit: no section of the node's, no private profile, whose key reads `private`
    // where a section it is shown names it.
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let shown = node.config_get(&member, &Get::default()).unwrap();
    let sections: Vec<&String> = shown.configuration.keys().collect();
    assert_eq!(sections, ["profiles", "rule-templates", "rules", "screens"]);
    assert!(shown.configuration["profiles"].get("ola").is_none());
    assert!(shown.configuration["profiles"].get("family").is_some());
    // A rule written for her alone is listed under its key, with hers read `private`.
    let quiet = ["rules", "ola-quiet", "scope", "profile"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        shown.configuration["rules"]["ola-quiet"]["scope"]["profile"],
        "private"
    );
    assert!(shown.withheld.contains(&quiet));
    assert!((shown.origins.iter()).all(|origin| {
        origin.path[0] != "http-requests" && origin.path.get(1).is_none_or(|key| key != "ola")
    }));
    let node_section = Get {
        section: Some("http-requests".into()),
    };
    let refused = node.config_get(&member, &node_section).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Permission);
    // A guest edits nothing, and is shown nothing.
    let guest = Caller::user("cat", Role::Guest, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    assert_eq!(
        node.config_get(&guest, &Get::default()).unwrap_err().kind,
        ErrorKind::Permission
    );
    // A token edits what the surfaces show and what their keys do, and is shown that alone.
    let administrator = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let limit = Grants::of_token(&[Scope::Administration], None, &BTreeSet::new());
    let token = administrator.with_token("panel", &limit).unwrap();
    let shown = node.config_get(&token, &Get::default()).unwrap();
    assert_eq!(shown.configuration.keys().collect::<Vec<_>>(), ["screens"]);
}

/// The step `config.get` names is the journal's newest, also where steps remembered from while the history was off
/// come after it in the history's list.
#[test]
fn the_step_that_left_the_documents_is_the_journal_s_newest() {
    let household = format!(
        "{}household: {{ configuration-history: false }}\n",
        written()
    );
    let mut home = running("get-step", &household);
    home.change(&[set(&RADIO, json!("Trójka"))]).unwrap();
    home.change(&[set(&["household", "configuration-history"], json!(true))])
        .unwrap();
    let kept = home.editor.journal().entries().unwrap();
    let switched_on = kept.last().unwrap().id.clone();
    let current = home.editor.current(true).unwrap();
    assert_eq!(current.step, Some(switched_on));
    // The step made while the history was off is still listed after it.
    assert_eq!(home.kinds().last(), Some(&StepKind::Change));
    assert_ne!(
        home.steps().last().map(|step| step.id.clone()),
        current.step
    );
}

/// What a member is not told of in the documents on disk, which may not be valid yet: a profile whose key cannot be a
/// profile's.
#[test]
fn a_member_is_not_shown_a_profile_whose_key_is_no_profile_s() {
    use jukelet_api::config::Get;
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let (mut node, folder, _) = running("get-unparsed", &written()).kept();
    let text = home_yaml(&folder).replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  Ola: { name: Ola, home: stories, visibility: private }\n",
    );
    std::fs::write(folder.join("home.yaml"), text).unwrap();
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let shown = node.config_get(&member, &Get::default()).unwrap();
    let profiles = shown.configuration["profiles"].as_object().unwrap();
    assert_eq!(profiles.keys().collect::<Vec<_>>(), ["family"]);
    assert!((shown.origins.iter()).all(|origin| origin.path.get(1).is_none_or(|key| key != "Ola")));
    // This machine is shown it, as it is written.
    let whole = node.config_get(&Caller::local(), &Get::default()).unwrap();
    assert!(whole.configuration["profiles"].get("Ola").is_some());
}

/// A profile the documents on disk make private is private to `config.get` before the node runs it so.
#[test]
fn a_profile_made_private_on_disk_is_not_shown_before_it_is_applied() {
    use jukelet_api::config::Get;
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let household = written().replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  ola: { name: Ola, home: stories }\n",
    );
    let (mut node, folder, _) = running("get-made-private", &household).kept();
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let shown = node.config_get(&member, &Get::default()).unwrap();
    assert!(shown.configuration["profiles"].get("ola").is_some());
    let text = home_yaml(&folder).replace(
        "ola: { name: Ola, home: stories }",
        "ola: { name: Ola, home: stories, visibility: private }",
    );
    std::fs::write(folder.join("home.yaml"), text).unwrap();
    let shown = node.config_get(&member, &Get::default()).unwrap();
    assert!(
        shown.configuration["profiles"].get("ola").is_none(),
        "{shown:?}"
    );
    assert!((shown.origins.iter()).all(|origin| origin.path.get(1).is_none_or(|key| key != "ola")));
}

/// A private profile the node runs and a file no longer has, while a rule there still names it, reads `private` in
/// that rule.
#[test]
fn a_private_profile_taken_out_of_the_files_is_still_not_named() {
    use jukelet_api::config::Get;
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let (mut node, folder, _) = running("get-taken-out", &household_with_secrets()).kept();
    let text = home_yaml(&folder).replace(
        "  ola: { name: Ola, home: stories, visibility: private }\n",
        "",
    );
    assert!(!text.contains("ola: {"));
    std::fs::write(folder.join("home.yaml"), text).unwrap();
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let shown = node.config_get(&member, &Get::default()).unwrap();
    assert_eq!(
        shown.configuration["rules"]["ola-quiet"]["scope"]["profile"],
        "private"
    );
}

/// What belongs to a private profile alone is listed for a caller who may not be told of it, under the keys the
/// household chose, with the profile's key read `private`: a rule written for it and a screen only it has, also in a
/// section read alone; the profile itself is not shown, a document named after it is not named, and a word in place of
/// a key, as `active` for whom a rule plays, is shown as written.
#[test]
fn what_belongs_to_a_private_profile_alone_is_listed_with_private() {
    use jukelet_api::config::Get;
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let household = written().replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories, screens: [stories] }\n  ola: { name: Ola, home: ola-audiobooks, \
         screens: [ola-audiobooks, stories], visibility: private }\n",
    );
    let folder = folder("get-owned", &household);
    std::fs::write(
        folder.join("ola.yaml"),
        r#"schema: 1
screens:
  ola-audiobooks:
    name: Audiobooks
    placements:
      ola-crime: { item: { source: catalogue, path: album }, order: 10 }
rules:
  ola-bedtime:
    scope: { profile: ola }
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }
  evening:
    scope: household
    when: { time: "19:00" }
    then:
      - { do: play, with: { item: { source: catalogue, path: trojka }, profile: active } }
"#,
    )
    .unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();

    for section in [None, Some("rules"), Some("screens")] {
        let asked = Get {
            section: section.map(str::to_owned),
        };
        let shown = node.config_get(&member, &asked).unwrap();
        let text = serde_json::to_string(&shown).unwrap();
        assert!(!text.contains("Ola"), "{section:?}: {text}");
        assert!(!text.contains("ola.yaml"), "{section:?}: {text}");
        if section != Some("screens") {
            let rules = &shown.configuration["rules"];
            assert_eq!(
                rules["evening"]["then"][0]["with"]["profile"], "active",
                "{text}"
            );
            assert_eq!(
                rules["ola-bedtime"]["scope"]["profile"], "private",
                "{text}"
            );
            let bedtime = ["rules", "ola-bedtime", "scope", "profile"].map(str::to_owned);
            assert!(shown.withheld.contains(&bedtime.to_vec()), "{text}");
            let evening = (shown.origins.iter())
                .find(|origin| origin.path[..2] == ["rules", "evening"])
                .unwrap();
            assert_eq!(evening.document, "[withheld]");
            assert_eq!(evening.line, None);
        }
        if section != Some("rules") {
            let screens: Vec<&String> = shown.configuration["screens"]
                .as_object()
                .unwrap()
                .keys()
                .collect();
            assert_eq!(screens, ["ola-audiobooks", "stories"], "{text}");
        }
    }
    // The household's own sees it all.
    let whole = node.config_get(&Caller::local(), &Get::default()).unwrap();
    assert!(whole.configuration["rules"].get("ola-bedtime").is_some());
    assert!(
        whole.configuration["screens"]
            .get("ola-audiobooks")
            .is_some()
    );
    assert!((whole.origins.iter()).any(|origin| origin.document.ends_with("ola.yaml")));
}

/// A household with Ola's private profile, whose screen `ola-audiobooks` a key of the shared `stories` opens, and whose
/// rule `ola-bedtime` is written in `ola.yaml` beside the household's `evening`; with its node, in the folder of the
/// test `name`.
fn olas_household(name: &str) -> (Node, PathBuf) {
    let household = written()
        .replace(
            "      gone: { order: 40, item: { source: catalogue, path: deleted }, label: \"Missing\" }\n",
            "      gone: { order: 40, item: { source: catalogue, path: deleted }, label: \"Missing\" }\n      audiobooks: { order: 50, screen: ola-audiobooks }\n",
        ).replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories, screens: [stories] }\n  ola: { name: Ola, home: ola-audiobooks, \
         screens: [ola-audiobooks, stories], visibility: private }\n",
    );
    let folder = folder(name, &household);
    std::fs::write(
        folder.join("ola.yaml"),
        r#"schema: 1
screens:
  ola-audiobooks:
    name: Audiobooks
    placements:
      ola-crime: { item: { source: catalogue, path: album }, order: 10 }
rules:
  ola-bedtime:
    scope: { profile: ola }
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }
  evening:
    scope: household
    when: { time: "19:00" }
    then:
      - { do: play, with: { item: { source: catalogue, path: trojka }, profile: active } }
"#,
    )
    .unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    (node, folder)
}

/// The node judges a document's name within the folder of the household's documents: a private profile keyed as a
/// word of the folders the documents lie in leaves the household's own documents named, and a document of a folder of
/// its own within is withheld.
#[test]
fn a_document_is_named_within_the_folder_of_the_household() {
    use jukelet_api::config::Get;
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    // The tests' folders lie under `…/tmp/editor/`.
    assert!(env!("CARGO_TARGET_TMPDIR").contains("tmp"));
    let household = written().replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories, screens: [stories] }\n  tmp: { name: Tom, home: stories, \
         visibility: private }\n",
    );
    let folder = folder("named-within", &household);
    std::fs::create_dir_all(folder.join("profiles/tmp")).unwrap();
    std::fs::write(
        folder.join("profiles/tmp/rules.yaml"),
        "schema: 1\nrules:\n  quiet:\n    scope: household\n    then:\n      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }\n",
    )
    .unwrap();
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let shown = node.config_get(&member, &Get { section: None }).unwrap();
    let document = |entry: &str| {
        (shown.origins.iter())
            .find(|origin| origin.path.get(1).map(String::as_str) == Some(entry))
            .map(|origin| origin.document.clone())
            .unwrap_or_else(|| panic!("{entry}: {:?}", shown.origins))
    };
    assert!(
        document("stories").ends_with("home.yaml"),
        "{}",
        document("stories")
    );
    assert_eq!(document("quiet"), "[withheld]");
}

/// A value the caller is shown as `private` within a list, as the profile a step of a rule plays for (the household's
/// own, which a rule may name though it is private), holds that step and not the list: the caller adds steps before and
/// after it and changes the others, and the step stays as written, wherever it now stands; taking it away or changing
/// it is refused, saying why.
#[test]
fn a_step_that_plays_for_a_hidden_profile_is_kept_as_the_others_change() {
    use jukelet_api::config::Get;
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let (mut node, folder) = olas_household("withheld-step");
    let rule = json!({
        "scope": "household",
        "when": { "time": "07:00" },
        "then": [
            { "do": "play", "with": { "item": { "source": "catalogue", "path": "trojka" }, "profile": "ola" } },
            { "do": "playback.stop" },
        ],
    });
    node.change_configuration(
        &Caller::local(),
        &change(&[
            set(&["household", "profile"], json!("ola")),
            set(&["rules", "switch-back"], rule),
        ]),
    )
    .unwrap();
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let shown = |node: &mut Node| -> Vec<Value> {
        let rules = node
            .config_get(
                &member,
                &Get {
                    section: Some("rules".into()),
                },
            )
            .unwrap();
        rules.configuration["rules"]["switch-back"]["then"]
            .as_array()
            .unwrap()
            .clone()
    };
    let then = shown(&mut node);
    assert_eq!(then[0]["with"]["profile"], "private", "{then:?}");
    let (olas, stop) = (then[0].clone(), then[1].clone());
    let volume = json!({ "do": "volume.set", "with": { "percent": 20 } });
    let written = || {
        let layers = Layers::read(&folder).unwrap();
        layers.effective().unwrap().document()["rules"]["switch-back"]["then"].clone()
    };
    let with_ola = written()[0].clone();
    assert_eq!(with_ola["with"]["profile"], "ola");
    let path = ["rules", "switch-back", "then"];
    // A third step after them, one before them, and the other step changed: Ola's step stays as written.
    for then in [
        json!([olas.clone(), stop.clone(), volume.clone()]),
        json!([volume.clone(), olas.clone(), stop.clone()]),
        json!([olas.clone(), volume.clone()]),
    ] {
        node.change_configuration(&member, &change(&[set(&path, then.clone())]))
            .unwrap_or_else(|error| panic!("{then}: {error:?}"));
        let now = written();
        let index = (then.as_array().unwrap().iter())
            .position(|step| *step == olas)
            .unwrap();
        assert_eq!(now[index], with_ola, "{now}");
        assert_eq!(
            now.as_array().unwrap().len(),
            then.as_array().unwrap().len(),
            "{now}"
        );
    }
    // Taking Ola's step away, or changing it, is refused, saying why; nothing is written.
    let before = written();
    let mut changed = olas.clone();
    changed["with"]["item"]["path"] = json!("album");
    for then in [json!([volume.clone()]), json!([changed, volume.clone()])] {
        let error = node
            .change_configuration(&member, &change(&[set(&path, then.clone())]))
            .unwrap_err();
        assert_eq!(
            error.kind,
            jukelet_api::error::ErrorKind::Conflict,
            "{then}: {error:?}"
        );
        assert_eq!(
            error.reason.as_deref(),
            Some("withheld"),
            "{then}: {error:?}"
        );
        assert_eq!(
            error.message,
            "this value holds something you are not shown; it cannot be changed or removed here"
        );
    }
    assert_eq!(written(), before);
}

/// A caller that writes the key of a profile it may not be told of is answered as for a key no profile has: the same
/// refusal, word for word, so that what it may write tells it nothing of which hidden profiles there are.
#[test]
fn a_hidden_profile_s_key_is_refused_as_an_unknown_one() {
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let (mut node, folder) = olas_household("withheld-probe");
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let before = std::fs::read_to_string(folder.join("ola.yaml")).unwrap();
    let mut answers = Vec::new();
    for key in ["ola", "nobody"] {
        let rule = json!({
            "scope": { "profile": key },
            "then": [ { "restrict": { "play": "deny", "items": [ { "source": "catalogue", "path": "sam/1" } ] } } ],
        });
        let refused = node
            .change_configuration(&member, &change(&[set(&["rules", "probe"], rule)]))
            .unwrap_err();
        answers.push((
            refused.kind,
            refused.reason,
            refused.message.replace(&format!("'{key}'"), "<key>"),
        ));
        let scope = set(&["rules", "evening", "scope"], json!({ "profile": key }));
        let refused = node
            .change_configuration(&member, &change(&[scope]))
            .unwrap_err();
        answers.push((
            refused.kind,
            refused.reason,
            refused.message.replace(&format!("'{key}'"), "<key>"),
        ));
        // Within a list too: a step of the shared rule that switches to the profile.
        let then = json!([
            { "do": "play", "with": { "item": { "source": "catalogue", "path": "trojka" }, "profile": "active" } },
            { "do": "profile.switch", "with": { "profile": key } },
        ]);
        let refused = node
            .change_configuration(
                &member,
                &change(&[set(&["rules", "evening", "then"], then)]),
            )
            .unwrap_err();
        answers.push((
            refused.kind,
            refused.reason,
            refused.message.replace(&format!("'{key}'"), "<key>"),
        ));
    }
    assert_eq!(answers[..3], answers[3..], "{answers:#?}");
    assert_eq!(answers[0].1.as_deref(), Some("invalid-configuration"));
    assert_eq!(
        std::fs::read_to_string(folder.join("ola.yaml")).unwrap(),
        before
    );
}

/// Where the configuration takes any text as a profile's, as a plugin's setting `profile`, a caller that writes the key
/// of a profile it may not be told of is answered as one that writes a key no profile has: both are refused
/// `withheld`, so that neither the answer nor what it would read after tells it the profile is there.
#[test]
fn a_hidden_profile_s_key_is_refused_as_an_unknown_one_where_any_key_is_taken() {
    use jukelet_api::token::Scope;
    use jukelet_host::caller::{Grants, Role};
    use std::collections::BTreeSet;

    let (mut node, folder) = olas_household("withheld-probe-settings");
    // A token of an administrator is shown the screens alone, no private profile among them.
    let administrator = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let limit = Grants::of_token(&[Scope::Administration], None, &BTreeSet::new());
    // The token's call as its administrator confirmed it: a plugin's settings are the node's to administer.
    let member = (administrator.clone().with_token("panel", &limit).unwrap())
        .confirmed_by(&administrator)
        .unwrap();
    let before = home_yaml(&folder);
    let path = ["outputs", "browser", "settings", "profile"];
    let answers: Vec<_> = ["ola", "nobody"]
        .into_iter()
        .map(|key| {
            let refused = node
                .change_configuration(&member, &change(&[set(&path, json!(key))]))
                .unwrap_err();
            (refused.kind, refused.reason, refused.message)
        })
        .collect();
    assert_eq!(answers[0], answers[1], "{answers:#?}");
    assert_eq!(answers[0].1.as_deref(), Some("withheld"));
    assert_eq!(home_yaml(&folder), before);
    // The local caller, shown every profile, writes a key no profile has there.
    node.change_configuration(&Caller::local(), &change(&[set(&path, json!("nobody"))]))
        .unwrap();
}

/// That `error` refuses a step as one that would change a value the caller is shown as `private`.
fn assert_withheld(error: &jukelet_api::error::Error) {
    assert_eq!(
        error.kind,
        jukelet_api::error::ErrorKind::Conflict,
        "{error:?}"
    );
    assert_eq!(error.reason.as_deref(), Some("withheld"), "{error:?}");
}

/// No edit made for a caller changes what is withheld from it, whatever path it names: a section dropped as a whole
/// would take away the key of a profile the caller is not told of, written in a rule, and is refused; the section set
/// as it was shown keeps that key as written.
#[test]
fn a_whole_section_is_not_changed_over_what_is_withheld() {
    use jukelet_api::config::Get;
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let (mut node, folder) = olas_household("withheld-section");
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let files = || {
        (["home.yaml", "ola.yaml"].map(|name| std::fs::read_to_string(folder.join(name)).unwrap()))
            .join("\n")
    };
    let before = files();
    let shown = node
        .config_get(
            &member,
            &Get {
                section: Some("rules".into()),
            },
        )
        .unwrap();
    let dropped = Edit::Drop {
        path: vec!["rules".into()],
    };
    let error = node
        .change_configuration(&member, &change(&[dropped]))
        .unwrap_err();
    assert_withheld(&error);
    assert_eq!(files(), before);
    assert_eq!(
        shown.configuration["rules"]["ola-bedtime"]["scope"]["profile"],
        "private"
    );
    let as_shown = set(&["rules"], shown.configuration["rules"].clone());
    node.change_configuration(&member, &change(&[as_shown]))
        .unwrap();
    let layers = Layers::read(&folder).unwrap();
    let rules = layers.effective().unwrap().document()["rules"].clone();
    assert_eq!(rules["ola-bedtime"]["scope"]["profile"], "ola");
}

/// A step taken back for a caller is held to what is withheld from it too: an undo that would take away a rule that
/// names a profile made private since, which the caller is shown as `private`, is refused.
#[test]
fn an_undo_does_not_take_away_what_is_withheld() {
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let (mut node, folder) = olas_household("withheld-undo");
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let files = || {
        (["home.yaml", "ola.yaml"].map(|name| std::fs::read_to_string(folder.join(name)).unwrap()))
            .join("\n")
    };
    // A rule the member made for Mia, whom the administrator has made private since: the member's undo would take
    // away what is now hers alone.
    let mia = json!({ "name": "Mia", "home": "stories", "screens": ["stories"] });
    node.change_configuration(&Caller::local(), &change(&[set(&["profiles", "mia"], mia)]))
        .unwrap();
    let quiet = json!({
        "scope": { "profile": "mia" },
        "then": [ { "restrict": { "play": "deny", "items": [ { "source": "catalogue", "path": "sam/1" } ] } } ],
    });
    node.change_configuration(&member, &change(&[set(&["rules", "quiet"], quiet)]))
        .unwrap();
    node.change_configuration(
        &Caller::local(),
        &change(&[set(&["profiles", "mia", "visibility"], json!("private"))]),
    )
    .unwrap();
    let before = files();
    let error = node
        .config_undo(&member, &Undo { session: None })
        .unwrap_err();
    assert_withheld(&error);
    assert_eq!(files(), before);
}

/// What `config.get` shows a caller as `private`, the key of a profile it may not be told of in a rule written for that
/// profile, is not changed by it: an edit of the rule as a whole, or of that key, is refused, and nothing is written.
/// What it sees of that profile's rule and screen otherwise, it changes, as the household's administrator does.
#[test]
fn what_reads_private_for_a_caller_is_not_changed_by_it() {
    use jukelet_host::caller::Role;
    use std::collections::BTreeSet;

    let (mut node, folder) = olas_household("change-owned");
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let before = std::fs::read_to_string(folder.join("ola.yaml")).unwrap();
    let edits = [
        set(&["rules", "ola-bedtime"], json!({ "scope": "household" })),
        set(
            &["rules", "ola-bedtime", "scope", "profile"],
            json!("family"),
        ),
        Edit::Drop {
            path: ["rules", "ola-bedtime", "scope"].map(String::from).to_vec(),
        },
    ];
    for edit in edits {
        let refused = node
            .change_configuration(&member, &change(core::slice::from_ref(&edit)))
            .unwrap_err();
        assert_withheld(&refused);
        assert_eq!(
            refused.message,
            "this value holds something you are not shown; it cannot be changed or removed here"
        );
    }
    assert_eq!(
        std::fs::read_to_string(folder.join("ola.yaml")).unwrap(),
        before
    );
    // What the member sees, it changes; so does the administrator.
    let evening = set(&["rules", "evening", "when", "time"], json!("20:00"));
    node.change_configuration(&member, &change(&[evening]))
        .unwrap();
    let renamed = set(&["screens", "ola-audiobooks", "name"], json!("Mine"));
    node.change_configuration(&member, &change(&[renamed]))
        .unwrap();
    let renamed = set(&["screens", "ola-audiobooks", "name"], json!("Books"));
    node.change_configuration(&Caller::local(), &change(&[renamed]))
        .unwrap();
}

/// Validation refuses a profile keyed `private`, the word the node writes in place of one a caller may not be told of;
/// documents not valid yet may still have one, as a person wrote them, and an administrator reads them as written:
/// the rule written for it is shown, not taken for a hidden profile's.
#[test]
fn a_rule_of_a_profile_keyed_private_is_shown_to_an_administrator() {
    use jukelet_api::config::Get;
    let (mut node, folder, _) = running("get-keyed-private", &written()).kept();
    let mut text = home_yaml(&folder).replace(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  private: { name: Guest, home: stories }\n",
    );
    text.push_str(
        r#"rules:
  guest-quiet:
    scope: { profile: private }
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }
"#,
    );
    std::fs::write(folder.join("home.yaml"), text).unwrap();
    for section in [None, Some("rules")] {
        let asked = Get {
            section: section.map(str::to_owned),
        };
        let whole = node.config_get(&Caller::local(), &asked).unwrap();
        assert_eq!(
            whole.configuration["rules"]["guest-quiet"]["scope"]["profile"], "private",
            "{section:?}"
        );
        assert!(
            !whole.withheld.contains(&vec!["rules".to_owned()]),
            "{section:?}"
        );
    }
}

/// The household with Dad's private profile and behaviours for him and for the family: on the screen, written as a
/// block, and on a tile, written as a flow map on the tile's line.
fn dads_behaviours(name: &str) -> (Node, PathBuf) {
    dads_behaviours_with(name, None)
}

/// [`dads_behaviours`] with the pack `tales` whose `screens.yaml` is `pack`, and `household` put in place of the
/// household's screen `stories`'s line.
fn dads_behaviours_with(name: &str, pack: Option<(&str, &str)>) -> (Node, PathBuf) {
    let household = written()
        .replace(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories }\n  dad: { name: Dad, home: stories, visibility: private }\n  \
             grandma: { name: Grandma, home: stories, visibility: private }\n",
        )
        .replace(
            "    name: Stories\n    placements:\n",
            "    name: Stories\n    behaviours:\n      profiles:\n        dad: { core.next: group }\n        \
             family: { core.next: artist }\n    placements:\n",
        )
        .replace(
            "label: \"Radio\" }",
            "label: \"Radio\", behaviours: { profiles: { dad: { core.next: group }, family: { core.next: group } } } }",
        );
    let household = match pack {
        Some((_, screen)) => household.replace("screens:\n", &format!("screens:\n{screen}")),
        None => household,
    };
    let folder = folder(name, &household);
    let packs = folder.with_extension("packs");
    let _ = std::fs::remove_dir_all(&packs);
    if let Some((screens, _)) = pack {
        let tales = packs.join("tales");
        std::fs::create_dir_all(&tales).unwrap();
        std::fs::write(
            tales.join("pack.yaml"),
            "schema: 1\nid: tales\nname: { en: Tales }\nversion: 1.0.0\n",
        )
        .unwrap();
        std::fs::write(tales.join("screens.yaml"), screens).unwrap();
    }
    let config = Layers::read_with_packs(&folder, Some(&packs))
        .unwrap()
        .config()
        .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder).with_packs(&packs);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    (node, folder)
}

fn member() -> Caller {
    use jukelet_host::caller::Role;
    Caller::user(
        "bob",
        Role::Member,
        None,
        Default::default(),
        Default::default(),
    )
    .unwrap()
}

/// A screen's and a tile's behaviours for a private profile are listed for a caller who may not be told of it under
/// `private`, in place of the profile's key, as a value that names it reads; where they are written is said by that
/// path, and so is what is withheld. Whoever may see the profile is shown its key.
#[test]
fn behaviours_of_a_private_profile_are_listed_under_private() {
    use jukelet_api::config::Get;
    let (mut node, _) = dads_behaviours("get-behaviours-private");
    let screen = ["screens", "stories", "behaviours", "profiles"];
    let tile = [
        "screens",
        "stories",
        "placements",
        "radio",
        "behaviours",
        "profiles",
    ];
    let at = |value: &Value, path: &[&str]| {
        path.iter()
            .fold(value.clone(), |value, key| value[key].clone())
    };
    for section in [None, Some("screens")] {
        let asked = Get {
            section: section.map(str::to_owned),
        };
        let shown = node.config_get(&member(), &asked).unwrap();
        let text = serde_json::to_string(&shown).unwrap();
        assert!(!names(&text, "dad") && !names(&text, "Dad"), "{text}");
        let configuration = Value::Object(shown.configuration.clone());
        assert_eq!(
            at(&configuration, &screen),
            json!({ "private": { "core.next": "group" }, "family": { "core.next": "artist" } }),
            "{text}"
        );
        assert_eq!(
            at(&configuration, &tile),
            json!({ "private": { "core.next": "group" }, "family": { "core.next": "group" } }),
            "{text}"
        );
        for path in [&screen[..], &tile[..]] {
            let mut path: Vec<String> = path.iter().map(|key| (*key).to_owned()).collect();
            path.push("private".into());
            assert!(shown.withheld.contains(&path), "{path:?}: {text}");
            // Where its value is written is said by the path shown, in the household's document.
            path.push("core.next".into());
            let origin = (shown.origins.iter())
                .find(|origin| origin.path == path)
                .unwrap_or_else(|| panic!("{path:?}: {text}"));
            assert!(origin.document.ends_with("home.yaml"), "{origin:?}");
        }
    }
    let whole = node
        .config_get(&Caller::local(), &Get { section: None })
        .unwrap();
    let configuration = Value::Object(whole.configuration);
    assert_eq!(
        at(&configuration, &screen)["dad"],
        json!({ "core.next": "group" })
    );
    assert!(whole.withheld.is_empty(), "{:?}", whole.withheld);
}

/// A map of behaviours by profile written back as it was shown, `private` in place of the hidden profile's key, keeps
/// that profile's entry as written while the caller changes the others; dropping or changing it, under the key shown
/// or within it, is refused `withheld`; a new entry under the hidden profile's key is answered as one under a key no
/// profile has.
#[test]
fn behaviours_of_a_hidden_profile_are_kept_as_written() {
    use jukelet_api::config::Get;
    let (mut node, folder) = dads_behaviours("change-behaviours-private");
    let behaviours = ["screens", "stories", "behaviours"];
    let shown = node
        .config_get(
            &member(),
            &Get {
                section: Some("screens".into()),
            },
        )
        .unwrap();
    let as_shown = shown.configuration["screens"]["stories"]["behaviours"].clone();
    let effective = || {
        let layers = Layers::read(&folder).unwrap();
        layers.effective().unwrap().document()["screens"]["stories"]["behaviours"].clone()
    };
    // Written back as shown, with the family's changed: Dad's entry stays as written.
    let mut changed = as_shown.clone();
    changed["profiles"]["family"]["core.next"] = json!("group");
    node.change_configuration(&member(), &change(&[set(&behaviours, changed)]))
        .unwrap();
    assert_eq!(
        effective()["profiles"],
        json!({ "dad": { "core.next": "group" }, "family": { "core.next": "group" } })
    );
    // Dropping Dad's entry, or changing it, is refused, and nothing is written.
    let before = home_yaml(&folder);
    let mut dropped = as_shown.clone();
    dropped["profiles"]
        .as_object_mut()
        .unwrap()
        .remove("private");
    let mut other = as_shown.clone();
    other["profiles"]["private"]["core.next"] = json!("artist");
    let at_private = |rest: &[&str]| -> Vec<String> {
        (behaviours
            .iter()
            .chain(&["profiles", "private"])
            .chain(rest))
        .map(|key| (*key).to_owned())
        .collect()
    };
    for edit in [
        set(&behaviours, dropped),
        set(&behaviours, other),
        Edit::Drop {
            path: at_private(&[]),
        },
        Edit::Set {
            path: at_private(&["core.next"]),
            value: json!("artist"),
        },
    ] {
        let refused = node
            .change_configuration(&member(), &change(core::slice::from_ref(&edit)))
            .unwrap_err();
        assert_withheld(&refused);
        assert_eq!(home_yaml(&folder), before, "{edit:?}");
    }
    // An entry for Dad on a tile that has none is answered as one for a profile there is not, word for word.
    let answers: Vec<_> = ["dad", "nobody"]
        .into_iter()
        .map(|key| {
            let path = [
                "screens",
                "stories",
                "placements",
                "album",
                "behaviours",
                "profiles",
                key,
            ];
            let refused = node
                .change_configuration(
                    &member(),
                    &change(&[set(&path, json!({ "core.next": "group" }))]),
                )
                .unwrap_err();
            (
                refused.kind,
                refused.reason,
                refused.message.replace(key, "<key>"),
            )
        })
        .collect();
    assert_eq!(answers[0], answers[1], "{answers:#?}");
    assert_eq!(answers[0].1.as_deref(), Some("invalid-configuration"));
    assert_eq!(home_yaml(&folder), before);
}

/// The patch of a command that reaches what holds Dad's private behaviours, as the family's behaviour on a tile whose
/// behaviours for him are written on the tile's line, would show his key, so it is withheld from a caller who may not
/// be told of him; the local caller, told of him, is given it. A change elsewhere on the screen, as another tile's
/// label, is given its patch.
#[test]
fn a_patch_that_reaches_a_hidden_profile_s_behaviours_is_withheld() {
    use jukelet_api::behaviour::SetBehaviour;
    use jukelet_api::tile::UpdateTile;
    let (mut node, _) = dads_behaviours("patch-behaviours-private");
    let next = SetBehaviour {
        behaviour: "core.next".into(),
        value: json!("artist"),
        profile: Some("family".parse().unwrap()),
        item_type: None,
        screen: Some("stories".parse().unwrap()),
        tile: Some("radio".parse().unwrap()),
        item: None,
        dry_run: true,
        session: None,
        description: None,
    };
    let withheld = node.behaviour_set(&member(), &next).unwrap();
    assert!(withheld.patch_withheld, "{withheld:?}");
    assert_eq!(withheld.patch, "");
    let told = node.behaviour_set(&Caller::local(), &next).unwrap();
    assert!(names(&told.patch, "dad"), "{told:?}");
    let relabel = UpdateTile {
        screen: "stories".parse().unwrap(),
        tile: "album".parse().unwrap(),
        content: None,
        label: Some("Albums".into()),
        icon: None,
        unset: Vec::new(),
        dry_run: true,
        session: None,
        description: None,
    };
    let elsewhere = node.tile_update(&member(), &relabel).unwrap();
    assert!(!elsewhere.patch_withheld, "{elsewhere:?}");
    assert!(elsewhere.patch.contains("Albums"), "{elsewhere:?}");
}

/// A label that is a hidden profile's key is answered as any other label, beside a tile with Dad's private behaviours
/// and on it: the patch is withheld or given by where the change writes, never by its words.
#[test]
fn a_label_beside_a_hidden_profile_s_behaviours_tells_nothing() {
    use jukelet_api::tile::UpdateTile;
    let (mut node, _) = dads_behaviours("patch-behaviours-label");
    for tile in ["album", "radio"] {
        let answers: Vec<_> = ["dad", "zzz"]
            .into_iter()
            .map(|label| {
                let relabel = UpdateTile {
                    screen: "stories".parse().unwrap(),
                    tile: tile.parse().unwrap(),
                    content: None,
                    label: Some(label.into()),
                    icon: None,
                    unset: Vec::new(),
                    dry_run: true,
                    session: None,
                    description: None,
                };
                let answer = node.tile_update(&member(), &relabel).unwrap();
                let said = serde_json::to_string(&answer).unwrap();
                said.replace(&format!("\"{label}\""), "<label>")
                    .replace(&format!(" {label}"), " <label>")
            })
            .collect();
        assert_eq!(answers[0], answers[1], "{tile}: {answers:#?}");
        assert_eq!(
            answers[0].contains("\"patch-withheld\":true"),
            tile == "radio",
            "{tile}: {answers:#?}"
        );
    }
}

/// A new entry under a hidden profile's key that holds a value naming another hidden profile is answered word for word
/// as one under a key no profile has that holds another such key: neither key is told by what the refusal says.
#[test]
fn a_new_entry_naming_another_hidden_profile_is_answered_as_an_unknown_one() {
    let action = |inner: &str| json!({ "core.next": { "do": "profile.switch", "with": { "profile": inner } } });
    a_new_entry_is_answered_as_an_unknown_one("change-behaviours-nested", &action);
}

/// As [`a_new_entry_naming_another_hidden_profile_is_answered_as_an_unknown_one`], where the other hidden profile is
/// named in a list within the entry.
#[test]
fn a_new_entry_with_a_list_naming_another_hidden_profile_is_answered_as_an_unknown_one() {
    let list = |inner: &str| json!({ "core.on-enter": [{ "do": "say.time" }, { "do": "profile.switch", "with": { "profile": inner } }] });
    a_new_entry_is_answered_as_an_unknown_one("change-behaviours-nested-list", &list);
}

fn a_new_entry_is_answered_as_an_unknown_one(name: &str, value: &dyn Fn(&str) -> Value) {
    let (mut node, folder) = dads_behaviours(name);
    let before = home_yaml(&folder);
    let answers: Vec<_> = [("dad", "grandma"), ("nobody", "nobody2")]
        .into_iter()
        .map(|(entry, inner)| {
            let path = [
                "screens",
                "stories",
                "placements",
                "album",
                "behaviours",
                "profiles",
                entry,
            ];
            let value = value(inner);
            let refused = node
                .change_configuration(&member(), &change(&[set(&path, value)]))
                .unwrap_err();
            (
                refused.kind,
                refused.reason,
                (refused.message)
                    .replace(inner, "<inner>")
                    .replace(entry, "<entry>"),
            )
        })
        .collect();
    assert_eq!(answers[0], answers[1], "{answers:#?}");
    assert_eq!(answers[0].1.as_deref(), Some("invalid-configuration"));
    assert_eq!(home_yaml(&folder), before);
}

/// Hidden profiles' behaviours the household writes on a pack's screen, beside the pack's own behaviours, are shown as
/// `private` and `private-2` by `config.get`, numbered from the layers merged as written, as the editor reads what is
/// written back: the behaviours written back as shown, with the family's changed, are made, and keep each entry as
/// written. A pack names no household's profile, nor do the defaults, and a section's key is in one household
/// document, so every entry of a map by profile is the household's: the numbering is the same in both.
#[test]
fn behaviours_of_hidden_profiles_on_a_pack_s_screen_are_kept_as_shown() {
    use jukelet_api::config::Get;
    let (mut node, folder) = dads_behaviours_with(
        "change-behaviours-pack",
        Some((
            "schema: 1\nscreens:\n  stories:\n    name: Tales\n    behaviours: { core.next: artist }\n",
            "  tales/stories:\n    behaviours:\n      profiles:\n        grandma: { core.next: group }\n        \
             family: { core.next: artist }\n        dad: { core.next: artist }\n",
        )),
    );
    let behaviours = ["screens", "tales/stories", "behaviours"];
    let tales = node
        .config_get(
            &Caller::local(),
            &Get {
                section: Some("screens".into()),
            },
        )
        .unwrap();
    assert_eq!(
        tales.configuration["screens"]["tales/stories"]["behaviours"]["core.next"],
        "artist"
    );
    let shown = node
        .config_get(
            &member(),
            &Get {
                section: Some("screens".into()),
            },
        )
        .unwrap();
    let mut as_shown = shown.configuration["screens"]["tales/stories"]["behaviours"].clone();
    assert_eq!(
        as_shown["profiles"],
        json!({
            "family": { "core.next": "artist" },
            "private": { "core.next": "artist" },
            "private-2": { "core.next": "group" },
        })
    );
    as_shown["profiles"]["family"]["core.next"] = json!("group");
    node.change_configuration(&member(), &change(&[set(&behaviours, as_shown)]))
        .unwrap();
    let layers = Layers::read_with_packs(&folder, Some(&folder.with_extension("packs"))).unwrap();
    let written =
        layers.effective().unwrap().document()["screens"]["tales/stories"]["behaviours"].clone();
    assert_eq!(
        written["profiles"],
        json!({
            "dad": { "core.next": "artist" },
            "family": { "core.next": "group" },
            "grandma": { "core.next": "group" },
        })
    );
}

/// A step through the key a hidden profile's entry is shown by, `private`, is kept in the history by the paths as
/// written, `dad`'s, as undo and the journal's `Paths:` read them; and the caller's undo takes it back.
#[test]
fn a_step_through_a_stand_in_key_is_kept_by_the_key_as_written() {
    use jukelet_api::config::Undo;
    let (mut node, folder) = dads_behaviours("change-behaviours-step-paths");
    let before = home_yaml(&folder);
    let profiles = ["screens", "stories", "behaviours", "profiles"];
    let at = |profile: &'static str| {
        let mut path = profiles.to_vec();
        path.extend([profile, "core.next"]);
        path
    };
    node.change_configuration(
        &member(),
        &change(&[
            set(&at("private"), json!("group")),
            set(&at("family"), json!("group")),
        ]),
    )
    .unwrap();
    assert_ne!(home_yaml(&folder), before);
    let entries = Journal::of(&folder).entries().unwrap();
    let step = entries.last().unwrap();
    let written: Vec<Vec<String>> = [at("dad"), at("family")]
        .iter()
        .map(|path| path.iter().map(|key| (*key).to_owned()).collect())
        .collect();
    assert_eq!(step.paths, written);
    node.config_undo(&member(), &Undo { session: None })
        .unwrap();
    assert_eq!(home_yaml(&folder), before);
}

/// A node of the household with Dad, private, whose behaviours are written on the tile `radio`, and the screen's
/// placements as `placements`.
fn dad_on_the_radio(name: &str, placements: &str) -> (Node, PathBuf) {
    let household = written()
        .replace(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories }\n  dad: { name: Dad, home: stories, visibility: private }\n",
        )
        .replace(
            "    placements:\n      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: \"🚒\" } }\n      \
             radio: { order: 20, item: { source: catalogue, path: trojka }, label: \"Radio\" }\n      \
             album: { order: 30, item: { source: catalogue, path: album } }\n      \
             gone: { order: 40, item: { source: catalogue, path: deleted }, label: \"Missing\" }\n",
            placements,
        );
    assert!(household.contains(placements), "{household}");
    let folder = folder(name, &household);
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut editor = Editor::new(&folder);
    editor.start(config.configuration_history).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    (node, folder)
}

/// A tile beside one whose behaviours are written for Dad, private, on one line in flow style, is changed: the line
/// shows Dad's key, so the patch is withheld from a member who may not be told of him, judged by where his entry is
/// written. Written in block style, the tile's line is its own, and its patch is given.
#[test]
fn a_patch_of_a_line_that_holds_a_hidden_profile_s_entry_is_withheld() {
    use jukelet_api::tile::UpdateTile;
    let relabel = UpdateTile {
        screen: "stories".parse().unwrap(),
        tile: "album".parse().unwrap(),
        content: None,
        label: Some("A".into()),
        icon: None,
        unset: Vec::new(),
        dry_run: true,
        session: None,
        description: None,
    };
    let flow = "    placements: { radio: { order: 20, item: { source: catalogue, path: trojka }, behaviours: { \
                profiles: { dad: { core.next: group } } } }, album: { order: 30, item: { source: catalogue, path: \
                album } } }\n";
    let block = "    placements:\n      radio:\n        order: 20\n        item: { source: catalogue, path: trojka }\n        \
                 behaviours: { profiles: { dad: { core.next: group } } }\n      album:\n        order: 30\n        \
                 item: { source: catalogue, path: album }\n";
    for (style, placements, withheld) in [("flow", flow, true), ("block", block, false)] {
        let (mut node, _) = dad_on_the_radio(&format!("patch-one-line-{style}"), placements);
        let answer = node.tile_update(&member(), &relabel).unwrap();
        assert_eq!(answer.patch_withheld, withheld, "{style}: {answer:?}");
        assert_eq!(answer.patch.is_empty(), withheld, "{style}: {answer:?}");
        let told = node.tile_update(&Caller::local(), &relabel).unwrap();
        assert!(
            !told.patch_withheld && told.patch.contains("A"),
            "{style}: {told:?}"
        );
        let made = node
            .tile_update(
                &member(),
                &UpdateTile {
                    dry_run: false,
                    ..relabel.clone()
                },
            )
            .unwrap();
        assert_eq!(made.patch_withheld, withheld, "{style}: {made:?}");
    }
}
