//! Configuration: changing it, and the history of its changes (ADR 0005, ADR 0044).
//!
//! A household's configuration is layers of documents: the defaults of the release, the packs, and the household's
//! own documents above them. A change here edits the household's documents in place, keeping their comments and
//! layout, and is applied at once. The node keeps each change as a step of a history beside the documents, unless
//! the household switches that off, so that a change can be looked at and taken back.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `config.change`: change the household's documents. All edits are made together; the configuration that results
/// is validated as a whole and applied without a restart, or nothing is changed and the error says what is wrong.
/// What each section takes, with its options, patterns, ranges and defaults, is in `config.schema`. The change is one
/// step of the history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Change {
    /// The edits, made in this order.
    pub edits: Vec<Edit>,
    /// The editing session the change belongs to, as the caller names it: the panel names one for each time a person
    /// edits, so that the history shows their steps together and `config.undo` takes back their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for Change {
    const NAME: &'static str = "config.change";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// One edit of the household's documents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Edit {
    /// Put a value at a path, in place of what the household's documents say there: in the document that says it,
    /// or, for something new, in the one that holds the other entities of its section. A map is put key by key, so
    /// that what the documents say of the keys it keeps stays as written. The value overrides what the packs and the
    /// defaults say; a map merges with theirs, and the map `{ "$remove": true }` removes what they say.
    Set {
        /// The keys that lead to the value: `["screens", "stories", "placements", "sam", "label"]`.
        path: Vec<String>,
        value: Value,
    },
    /// Take what the household's documents say at a path out of them, so that what the packs and the defaults say
    /// shows again. Dropping what is not there changes nothing.
    Drop { path: Vec<String> },
}

/// `config.overrides`: what the household's documents override of the packs and the defaults, value by value. A caller
/// is shown the overrides of the sections it may edit, as `config.change` lets it, and none of a profile it may not be
/// told of.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Overrides {}

impl Operation for Overrides {
    const NAME: &'static str = "config.overrides";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::EditAny;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Overridden;
}

/// `config.schema`: the JSON Schema of the configuration as this node reads it, whole or one section: what each
/// section takes, with its options, patterns, ranges and defaults. It is the node's program's, and names nothing of
/// the household; its keyword `x-jukelet-version`, which a validator passes over, names the program's version.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Schema {
    /// One section of a document, as `rules`: its schema alone, with the definitions it uses. A section the
    /// configuration does not have is refused with those it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl Operation for Schema {
    const NAME: &'static str = "config.schema";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    /// A JSON Schema of draft 2020-12.
    type Output = Value;
}

/// `config.get`: the configuration as the household's documents, the packs and the defaults say it now, merged, whole
/// or one section, with where each value is written. It is what an editor shows before it calls `config.change`: the
/// paths of its values are those an edit names, and the rules that templates make are not in it, as no document
/// writes them. It is read from the documents as they are, which the node runs once they are valid.
///
/// A caller is shown the sections it may edit, as `config.change` lets it, and none of a profile it may not be told
/// of, private where the node runs it so or the documents make it so; where a value names such a profile elsewhere,
/// its key reads `private`. What can grant access is withheld: every text value of a header of an HTTP request, every
/// value in a plugin's settings of a member whose name says it holds a password, a token, a secret or a key, and of
/// every address the name and password before its host, its query and a segment of its path that looks like a token,
/// as the node's log leaves them out. `{ secret: <name> }` names a secret and is shown. Each value that differs from
/// what is written is listed in `withheld`, a list as a whole, and an editor does not write it back.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigGet")]
pub struct Get {
    /// One section of a document, as `rules`. A section the configuration does not have is refused with those it
    /// has, as `config.schema` refuses it; one the caller may not edit is refused as `config.change` would refuse it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl Operation for Get {
    const NAME: &'static str = "config.get";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::EditAny;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Current;
}

/// The configuration as it is now, for an editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigCurrent")]
pub struct Current {
    /// The merge of the layers, shaped as a document of `config.schema` is: the sections the caller is shown, or the
    /// one it asked for.
    pub configuration: serde_json::Map<String, Value>,
    /// Where each value of `configuration` is written, value by value: each value that is not a map, and each empty
    /// map, in the order of their paths. The layer `files` is the household's own documents, which `config.change`
    /// edits in place; a value of `packs` or `defaults` is overridden there.
    pub origins: Vec<Origin>,
    /// The paths of the values that differ from what is written, as said above.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub withheld: Vec<Vec<String>>,
    /// What the documents of every layer are now, as a digest of their names and texts under a key of the node's
    /// own: it changes with every change of what `configuration` is merged from, a person's edit of a file, a pack put
    /// in place and a release's defaults too, so a client that kept it knows whether what it shows is stale. It
    /// changes too with a part the caller is not shown, and when the node starts again; it tells nothing of the
    /// documents' text.
    pub revision: String,
    /// The step of `config.history` that left the documents as they are now; missing while the node keeps no
    /// history, and while a person's edit of a file is not yet a step of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// Asked for an assistant, with `jukelet-via: mcp`: the node judged the documents of `origins` as for one, by
    /// their paths within the folder of the household's documents, with every profile no station offers taken as one
    /// the caller may not be told of. Missing otherwise.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub judged_for_assistant: bool,
}

/// Where one value of the configuration is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigOrigin")]
pub struct Origin {
    /// The keys that lead to the value.
    pub path: Vec<String>,
    /// The layer: `defaults`, `packs` or `files`.
    pub layer: String,
    /// The document: a file's path on the node; `[withheld]` where the words of its path within the folder of the
    /// household's documents, or of its whole path for a document elsewhere, without the extension, its runs of
    /// letters and digits in any case, name a profile the caller may not be told of, and then without `line` and
    /// `column`.
    pub document: String,
    /// The line and the column in the document, counted from 1, where they are known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u64>,
}

/// The overrides of the household's documents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Overridden {
    pub overrides: Vec<Override>,
}

/// One value that the household's documents say over what the packs or the defaults say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Override {
    /// The keys that lead to the value.
    pub path: Vec<String>,
    pub effect: Effect,
    /// What the layers below say there, if they say anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// What the household's documents put there; nothing where they remove.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
    /// Where the value below is written, if there is one: the panel shows that it is defined in a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined: Option<Place>,
}

/// What an override does to the layers below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    /// There was nothing below.
    Adds,
    Changes,
    Removes,
    /// It says what the layers below say already.
    ChangesNothing,
    /// It removes what is not there.
    RemovesNothing,
}

/// Where a value of the configuration is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Place {
    /// The layer: `defaults`, `packs` or `files`.
    pub layer: String,
    /// The document: a file's path on the node.
    pub document: String,
    /// The line and the column in the document, counted from 1, where they are known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u64>,
}

/// `config.history`: the steps of the history of the configuration, oldest first (ADR 0044). Each says who made it,
/// how, and what it changed in the household's documents, as a unified diff. `after` gives only the steps after the
/// one it names, which an earlier answer gave; at most a hundred come in one answer. An answer of a node that keeps
/// no history has no steps.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigHistory")]
pub struct History {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

impl Operation for History {
    const NAME: &'static str = "config.history";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Steps;
}

/// Steps of the history of the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigSteps")]
pub struct Steps {
    pub steps: Vec<Step>,
    /// Whether the node keeps the history now (`household.configuration-history`).
    pub kept: bool,
    /// The step to ask `after` to read on from, when the history has more than this answer gave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_after: Option<String>,
}

/// One step of the history of the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigStep")]
pub struct Step {
    /// The step's identifier (`chg_` and 26 base-32 digits), in the order of the steps.
    pub id: String,
    /// When, in UTC as RFC 3339 writes it, by the clock of the node's machine.
    pub at: String,
    /// Who made it, for a step of a caller of the API; missing for a person's edit of a document and for what the
    /// node did itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<crate::audit::Who>,
    pub how: StepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The steps that this one takes back, for an undo, a revert or a restore.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes_back: Vec<String>,
    /// The keys that lead to what the step edited, as the caller named them; empty for a person's edit of a document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<Vec<String>>,
    /// What the step changed in the household's documents, as a unified diff with their paths relative to the
    /// configuration's folder.
    pub patch: String,
}

/// How a step of the history was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "ConfigStepKind")]
pub enum StepKind {
    /// Where the history begins: the documents as they were when the node first kept it, or when the household
    /// switched it on again or deleted it. Nothing before it can be restored.
    Start,
    /// A change through the API (`config.change`), the panel's and an assistant's among them.
    Change,
    /// A person's edit of a document, seen when the node applied the configuration it gives.
    File,
    /// What the node did itself: an item pinned from a device, or the documents of an earlier version brought over.
    Node,
    /// `config.undo`.
    Undo,
    /// `config.revert`.
    Revert,
    /// `config.restore`.
    Restore,
}

/// `config.undo`: take back the caller's last step that is not taken back yet, of the editing session `session` if
/// it names one. It is refused when another step changed the same lines of a document since, or when what results is
/// not valid. The undo is a step of its own.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigUndo")]
pub struct Undo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl Operation for Undo {
    const NAME: &'static str = "config.undo";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    /// The step that the undo took back.
    type Output = String;
}

/// `config.revert`: take back one step of the history, whoever made it, by applying its patch in reverse to the
/// documents as they are now. It is refused when a later step changed the same lines, or when what results is not
/// valid. The revert is a step of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigRevert")]
pub struct Revert {
    pub step: String,
}

impl Operation for Revert {
    const NAME: &'static str = "config.revert";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `config.restore`: bring the household's documents back to what they were before a step, by taking back that step
/// and every later one, newest first. It is refused for a step before where the history begins, and when what results
/// is not valid. The restore is a step of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigRestore")]
pub struct Restore {
    pub before: String,
}

impl Operation for Restore {
    const NAME: &'static str = "config.restore";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `config.history-delete`: delete every step of the history of the configuration. The documents stay as they are;
/// a node that keeps the history begins it again from them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfigHistoryDelete")]
pub struct HistoryDelete {}

impl Operation for HistoryDelete {
    const NAME: &'static str = "config.history-delete";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// What a command that changes the configuration one thing at a time did, or with `dry-run` would do: `screen.*`,
/// `tile.*` and `behaviour.set` and `behaviour.clear`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Edited {
    /// The key of what the command made or changed: the screen's, the tile's or the behaviour's. A tile's key made
    /// from its label is said here.
    pub key: String,
    /// Whether the change was made: `false` for a dry run.
    pub made: bool,
    /// The step of the configuration's history the change is, which `config.undo` takes back; nothing for a dry run
    /// and for a change that changed nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// The edits of the household's documents the command is made of, as `config.change` takes them, but for those
    /// that name a profile the caller may not be told of, or a tile that names one, which `screen.get` shows as
    /// `private`: those are left out, and counted in `edits-withheld`.
    pub edits: Vec<Edit>,
    /// How many of the command's edits are left out of `edits`, as they name a profile the caller may not be told
    /// of or a tile that names one, or set what can grant access. The change is made all the same.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub edits_withheld: u32,
    /// The lines of the household's documents that the change makes and takes away, as a unified diff without the
    /// lines around them, with their paths relative to the configuration's folder, a path that names a profile the
    /// caller may not be told of read `[withheld]`, as in `config.get`'s origins; empty where nothing changes, and
    /// where it is withheld.
    pub patch: String,
    /// Whether the patch is withheld: the change names a profile the caller may not be told of, where the configuration
    /// takes a profile's key (in its edits, or in what they replace or take away; a label names nobody), or it writes
    /// at, above or within behaviours by profile that hold such a profile's entry, or a line it makes or takes away is
    /// one such an entry is written on, as a line in flow style that holds it beside what is changed, or its lines hold
    /// what can grant access, as an address with a password, which `config.get` leaves out. The change is made all the
    /// same, and `config.undo` takes it back.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub patch_withheld: bool,
    /// The household's profiles the change names, as `patch-withheld` reads them, of those the caller may be told of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    /// Asked for an assistant, with `jukelet-via: mcp`: the node judged the answer as for one, as `config.get` judges
    /// its own, with every profile no station offers taken as one the caller may not be told of, in the patch, its
    /// documents' names, the edits and `profiles`, and as the step was made. Missing otherwise.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub judged_for_assistant: bool,
}
