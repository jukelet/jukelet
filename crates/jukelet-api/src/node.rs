//! The node itself: what it has.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `node.overview`: the surfaces and outputs of the node, for a client that does not know their names yet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Overview {}

impl Operation for Overview {
    const NAME: &'static str = "node.overview";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Described;
}

/// What a node has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Described {
    /// The attached surfaces that can be named in the API, in the order of their names, each name once.
    #[schemars(with = "Vec<String>")]
    pub surfaces: Vec<ConfigKey>,
    /// The stations of the node, in the order of their names.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub stations: Vec<ConfigKey>,
    /// The attached outputs, in the order of their names.
    #[schemars(with = "Vec<String>")]
    pub outputs: Vec<ConfigKey>,
    /// The output that presses on the surfaces of the node's first station play on, as `station-details` names each
    /// station's. It is named also while it is not attached.
    #[schemars(with = "String")]
    pub default_output: ConfigKey,
    /// Each station of `stations`, in that order, with its output and its attached surfaces, so that a client shows a
    /// surface and follows the output its presses play on.
    #[serde(default)]
    pub station_details: Vec<StationDetails>,
    /// Whether the node has a place to keep changes of its configuration (ADR 0005). Without one,
    /// `config.change` and `config.overrides` are refused, and a client need not offer or ask them.
    #[serde(default)]
    pub keeps_changes: bool,
    /// The sources whose services ask for a sign-in, in the order of their names: those that the configuration gives
    /// accounts, each with its accounts and whether they are signed in (F-SRC-9, F-SRC-10), and those that refuse
    /// for want of a sign-in without any, so that a client says which sign-in is missing.
    #[serde(default)]
    pub sources: Vec<SourceDetails>,
    /// What each source of the configuration asked of its service, in the order of their names.
    #[serde(default)]
    pub requests: Vec<SourceRequests>,
    /// The plugin instances that failed and do not run now (F-PLG-4): those the node makes anew after a wait and
    /// those it gave up on, sources first, then outputs, then surfaces, then integrations, each in the order of its
    /// name. While an instance is here, the items of a source are unavailable, the devices of an output or a surface
    /// count as gone, and an integration is told nothing.
    #[serde(default)]
    pub failed: Vec<FailedInstance>,
    /// How the node last replaced its state database at a start, when SQLite's check found it damaged (ADR 0006), as
    /// the file `state-replaced.json` in its state folder said when the node started; none when there was no such file.
    /// `node.clear-state-replaced` clears it at once; someone who deletes the file instead sees it gone once the node
    /// starts again. An integration that asks is told that the node replaced it, and whether from a snapshot, with
    /// `not shown to an integration` in place of each text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_replaced: Option<StateReplaced>,
    /// The automatic snapshots of the node's state that it could not take the last time it tried, each kind once, until
    /// it takes one again; none on a node that keeps its state in memory.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshots_failed: Vec<SnapshotFailed>,
    /// The purge of what a person deleted of the history that the node owes, while it owes one (ADR 0040): until it is
    /// made, what was deleted may still be read from the database file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purge_owed: Option<PurgeOwed>,
}

/// A purge of deleted history that the node owes, as `node.overview` says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PurgeOwed {
    /// What the purge waits for, as the node's log says it: a time with nothing playing and no key pressed, the next
    /// start for a database too large to purge while the node runs, or an hour after a purge that was held, failed,
    /// as for want of room on the disk, or stopped before it ended.
    pub waiting: String,
}

/// A damaged state database that the node replaced at a start, as `node.overview` says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StateReplaced {
    /// What SQLite's check found wrong with the state database.
    pub damage: String,
    /// The name of the file in the state folder under which the node kept the damaged database, with its log beside
    /// it, named as it with `-wal` after, when it had one.
    pub kept_as: String,
    /// The name of the automatic snapshot, in the folder `backups` of the state folder, that the node started from;
    /// none when no snapshot passed the check and the node started from a new state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<String>,
    /// What starting from the snapshot undid, said in words: what the state database kept since the snapshot was taken,
    /// by what the node's clock read then, deletions of history among it, whose plays are back until the history is
    /// deleted again; changes of the configuration are not in the database and stay. None when the node started from a
    /// new state, or for a replacement made before the node said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone: Option<String>,
}

/// An automatic snapshot of the node's state that it could not take, as `node.overview` says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SnapshotFailed {
    pub kind: SnapshotKind,
    /// Why it could not be taken the last time, as the node's log says it. An integration that asks is told
    /// `not shown to an integration` in its place.
    pub reason: String,
    /// When it could not be taken the first time since one was taken, as RFC 3339 writes it in UTC, to the second.
    pub since: String,
}

/// What an automatic snapshot of the node's state is for.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum SnapshotKind {
    /// The one the node takes once a day when its state changed, and at once after it replaced a damaged database.
    Daily,
    /// The one that replaces every snapshot taken before a deletion of history, so that none keeps what was deleted.
    AfterDeletion,
}

/// A plugin instance that failed, as `node.overview` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FailedInstance {
    pub kind: InstanceKind,
    /// How the configuration names it: a source, an output or an integration by its key, a surface by its place among
    /// its station's surfaces, as `virtual-surface/1`.
    pub name: String,
    /// The station whose surface it is; none for a source, an output or an integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    /// Its plugin, as the configuration names it.
    pub plugin: String,
    /// What happened to it last: the call it panicked in and what the panic said, or why it could not be made anew, as
    /// the log says it: without what grants access to an address or a secret an integration was handed, and cut to
    /// 500 characters. An integration that asks is told `not shown to an integration` in its place.
    pub failure: String,
    /// How many times it failed within ten minutes of its last failure.
    pub failures: u32,
    /// The seconds until the node makes it anew. None once it failed five times within ten minutes: the node then
    /// makes it anew only when it starts again or the configuration changes the instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again_in_s: Option<u32>,
}

/// What a plugin instance is to the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum InstanceKind {
    Source,
    Output,
    Surface,
    Integration,
}

/// `plugin.restart`: makes a plugin instance that failed anew at the node's next step, which comes within a second,
/// whether it waits to be made anew or was given up, and forgets how often it failed, as a change of its settings does
/// (F-PLG-4). It is named as `failed` of `node.overview` names it. Refused with `conflict` (`not-failed`) for an
/// instance that does not fail now: it runs again, or the configuration has none so named. The audit trail records who
/// asked for it before the node makes it anew, and it is not made when the trail cannot record it (`not-audited`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "PluginRestart")]
pub struct RestartPlugin {
    pub kind: InstanceKind,
    pub name: String,
    /// The station of a surface; none for a source, an output or an integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
}

impl Operation for RestartPlugin {
    const NAME: &'static str = "plugin.restart";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `node.clear-state-replaced`: clears what `state-replaced` of `node.overview` says, once whoever looks after the
/// node has read it, by deleting the file `state-replaced.json` of the node's state folder, and nothing else. The
/// damaged database the node kept stays where it is. The audit trail records it before the file is deleted, and the
/// file is not deleted when it cannot (`not-audited`). A node that says no replacement answers that it is done and
/// changes nothing; one whose file is gone already only forgets the replacement.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ClearStateReplaced {}

impl Operation for ClearStateReplaced {
    const NAME: &'static str = "node.clear-state-replaced";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// What a source asked of its service, as `node.overview` says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceRequests {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// How many requests the source's plugin sent through the node's HTTPS client since the node made it: at its
    /// start, or when the configuration last changed its plugin, its settings or its accounts. A request is counted
    /// when it is sent, whatever was answered. Not counted: an address the client is redirected to; what the node
    /// fetches itself of what the source named, as artwork at an address; what an output or the stream proxy fetches
    /// to play; and what a plugin reads without the node's client, as a folder of files. A source that asks no
    /// service has 0.
    pub requests: u64,
    /// The seconds the source's service still asks to be left alone, if it answered that it is asked too much
    /// (`rate-limited`): until then the node asks the source nothing that would ask the service, and shows what it
    /// knows of its items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_s: Option<u32>,
}

/// A source whose service asks for a sign-in, as `node.overview` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceDetails {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// The plugin that runs it, as the configuration names it: what the source's service asks of a household, as an
    /// app of its own at the service, depends on it.
    pub plugin: String,
    /// The address its service sends a browser back to once a person agreed to a sign-in, as the household registers
    /// it with its app at the service (OAuth's redirect URI), if the source says. Where it is the project's relay
    /// page, `https://auth.jukelet.org/callback`, the relay page sends the browser on to the node's page that began
    /// the sign-in; anywhere else, the person copies the address the browser ended at for `account.sign-in.finish`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect: Option<String>,
    /// Its accounts, in the order of their keys.
    pub accounts: Vec<AccountDetails>,
    /// Whether the source last answered a call that it needs a sign-in. While it does and none of `accounts` is
    /// signed out, the tiles of all its items show "authorisation needed", whoever listens: the source has no
    /// accounts in the configuration, or reports as signed in an account that its service refuses.
    pub refuses: bool,
}

/// An account at a source's service, as `node.overview` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct AccountDetails {
    /// Its key in the configuration, which the behaviour `core.account.<source>` names it by.
    pub account: String,
    /// What people call it: the configuration's label, or its key.
    pub label: String,
    /// Whether it is the account of those for whom nothing names another.
    pub default: bool,
    /// Whether its source says that it is signed in. While it is not, the tiles of the source's items show
    /// "authorisation needed" for the profiles that listen with it, and a press on one plays nothing. An account whose
    /// source has not said yet counts as signed in.
    pub signed_in: bool,
    /// Whether the source names the account. One it does not name is not signed in and no sign-in mends it: the
    /// configuration names an account the source does not have, or a source that has no accounts at all.
    pub known: bool,
}

/// `node.compatibility`: which of the items the node knows of its sources each attached output plays (F-OUT-5,
/// ADR 0015). An output's side is what it declared that it accepts, and the transformers are those the node runs. A
/// source declares nothing of its own: its side is the forms of the items the node knows of it now, those the
/// configuration names and those the source listed for a screen that is still kept, so it is a sample that grows and
/// shrinks as lists are shown and forgotten, and it says nothing of a source of which the node knows no item. Nothing
/// in the answer depends on which connection is away.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Compatibility {}

impl Operation for Compatibility {
    const NAME: &'static str = "node.compatibility";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Compatible;
}

/// The matrix of sources and outputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Compatible {
    /// The sources of the configuration, in the order of their names.
    pub sources: Vec<SourceOffers>,
    /// The attached outputs, in the order of their names.
    pub outputs: Vec<OutputAccepts>,
    /// The transformers the node runs, which stand between a form and an output that does not accept it:
    /// `file-server` and `stream-proxy`.
    pub transformers: Vec<String>,
    /// A cell for every source and every output, by source and then by output.
    pub cells: Vec<Cell>,
}

/// What a source offers, as far as the node knows its items: a sample, not a declaration of the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceOffers {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// How many of its items the node knows forms of: those the configuration names and those the source listed for
    /// a screen that is still kept. A container that is only entered has no forms and is not counted.
    pub items: u32,
    /// How many items of it the configuration names that the node knows nothing of: the source does not have them,
    /// or could not describe them yet. With `items` at 0 it tells a source whose items could not be described from
    /// one of which nothing is placed.
    pub undescribed: u32,
    /// The kinds of forms among them, each once, in the order of the words: `http-stream/http`,
    /// `http-stream/https`, `local-file`, and `service-uri/<service>` for each service.
    pub forms: Vec<String>,
}

/// What an output declared that it accepts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OutputAccepts {
    #[schemars(with = "String")]
    pub output: ConfigKey,
    /// The services whose content it plays with a client of its own.
    pub services: Vec<String>,
    /// The schemes of the streams it fetches itself: `http`, `https`.
    pub schemes: Vec<String>,
    /// Whether it reads files of the node.
    pub local_files: bool,
    /// The containers it plays. A stream or a file that names another is not accepted; one that names none is.
    pub containers: Vec<String>,
    /// The codecs it plays. A stream or a file that names another is not accepted; one that names none is.
    pub codecs: Vec<String>,
}

/// A source's items on an output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Cell {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    #[schemars(with = "String")]
    pub output: ConfigKey,
    pub plays: Plays,
    /// How many of the source's known items the output plays.
    pub playable: u32,
    /// How many of them are containers that the output does not play whole: a press on one plays or lists its
    /// entries, so it is neither played nor refused, and its entries are counted once the node knows them.
    pub opened: u32,
    /// The transformers that some of those are played through, each once.
    pub through: Vec<String>,
    /// The items it does not play, by why not.
    pub unplayable: Vec<Unplayable>,
}

/// How much of a source an output plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Plays {
    /// Every item the node knows of the source that a press plays or refuses. It says nothing of the items of the
    /// source that the node does not know.
    All,
    /// Some of them.
    Some,
    /// None of them.
    None,
    /// The node knows no item of the source that a press plays or refuses, so nothing can be said: nothing of it is
    /// placed or listed, or what is placed could not be described (`undescribed` of the source).
    Unknown,
}

/// Items of a source that an output does not play for one reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Unplayable {
    pub because: NotPlayableBecause,
    /// The reason in words, as the refusal of a press on such an item says it.
    pub reason: String,
    pub items: u32,
}

/// Why an output does not play an item (ADR 0015).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum NotPlayableBecause {
    /// The item exists only at a service whose client the output does not have.
    ServiceNotSupported,
    /// The output would fetch the stream or read the file, but does not play the way its sound is stored.
    EncodingNotSupported,
    /// The output accepts none of the item's forms, also not through a transformer.
    NoAcceptedForm,
}

/// A station of the node, as `node.overview` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StationDetails {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    /// The output that presses on its surfaces play on. It is named also while it is not attached.
    #[schemars(with = "String")]
    pub output: ConfigKey,
    /// Its attached surfaces that can be named in the API, in the order of their names.
    #[schemars(with = "Vec<String>")]
    pub surfaces: Vec<ConfigKey>,
}

/// `node.devices`: the devices of outputs and surfaces that the node sees, whether the configuration uses them yet or
/// not, by plugin, with what `config.change` writes to use one: for the first start of the WebUI and its settings of
/// devices (F-WEB-3).
///
/// A plugin of which the configuration has an instance answers with the devices its instances report, and an output
/// device a station plays on that its instance does not report is listed as `unreachable`. A plugin of which it has
/// none is searched by the node's program where the program can search it: on the first call, and again on a call a
/// minute after the last search. The search runs beside the node; the answer says `searching` while it does and lists
/// what the last search found, so a client calls again a moment later. A search opens no device and sends a device no
/// command: it asks a speaker on the network what it is called, and reads the machine's list of attached devices, so
/// it neither disturbs what plays nor takes a device that another program holds. A plugin whose devices come from its
/// settings or from an account, and not from a search, is listed with `not-searchable` and the reason.
///
/// An instance of an output or a surface plugin has every device of the plugin that it finds. So a plugin without an
/// instance names the instance to write (`add`); an output's device names the value of a station's `output` that
/// plays on it (`output`), with the key `add` proposes where there is no instance yet; and a surface's device is used by
/// the station whose `surfaces` has the plugin's instance. Writing these is `config.change` of the sections `outputs`
/// and `stations`, which a person confirms for a token.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "NodeDevices")]
pub struct Devices {}

impl Operation for Devices {
    const NAME: &'static str = "node.devices";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = SeenDevices;
}

/// What devices the node sees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SeenDevices {
    /// The output plugins first, then the surface plugins, each in the order of their names: those the configuration
    /// has an instance of and those the node's program has.
    pub plugins: Vec<DevicePlugin>,
}

/// What a device is to the node.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceKind {
    /// A device that plays: a speaker, the machine's own sound.
    Output,
    /// A control surface: a deck of keys.
    Surface,
}

/// The devices of one plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DevicePlugin {
    pub kind: DeviceKind,
    /// The plugin, as the configuration names it.
    pub plugin: String,
    pub found_by: FoundBy,
    /// Why its devices cannot be searched for, or why the last search failed or has not ended; `devices` then lists
    /// what the last search that did not fail found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Whether a search for its devices runs now: call again for what it finds.
    #[serde(default)]
    pub searching: bool,
    /// The instance to write where the configuration has none of the plugin and a search can find its devices. None
    /// for a plugin that is not searchable, whose instance needs settings the node does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<NewInstance>,
    /// Its devices: those of each instance in the order of the instances, then those a search found, each in the order
    /// of their identifiers.
    pub devices: Vec<SeenDevice>,
}

/// How the devices of a plugin were learnt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum FoundBy {
    /// From the configuration's instances of the plugin, as they report them.
    Instances,
    /// By the last search, as the configuration has no instance of the plugin.
    Search,
    /// Not at all while the configuration has no instance of the plugin: its devices come from its settings or from an
    /// account, as `reason` says.
    NotSearchable,
}

/// An instance of a plugin to write into the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct NewInstance {
    /// For an output, a key of `outputs` that no output has yet: the instance is written at `["outputs", <key>]`. None
    /// for a surface, whose instance is added to the list `surfaces` of the station that is to have its devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub key: Option<ConfigKey>,
    /// The instance as a document writes it, as `{ "plugin": "network-speakers" }`.
    pub instance: serde_json::Value,
}

/// A device the node sees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SeenDevice {
    /// Its identifier, as its plugin names it: the same while it is the same device, as a speaker's room as a word or
    /// a deck's serial number in lower case.
    pub id: String,
    /// What it is called, as a speaker's room; its identifier where the node has not seen it.
    pub name: String,
    /// What the device is, as its maker or the system names it, where a search said; a device's plugin does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub state: DeviceState,
    /// The instance of the configuration that has it, named as `failed` of `node.overview` names an instance; none for
    /// a device a search found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<DeviceInstance>,
    /// The stations that use it, in the order of their keys: those that play on an output's device, and the station
    /// whose surface it is.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub stations: Vec<ConfigKey>,
    /// For an output's device, the value of a station's `output` that plays on it, as `speakers/kitchen`: with the key of
    /// its instance, or the key `add` proposes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub output: Option<ConfigKey>,
}

/// Whether a device can be used now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceState {
    /// Its instance reports it, or the last search found it.
    Available,
    /// A station plays on it and its instance does not report it now, or failed.
    Unreachable,
}

/// The instance of the configuration that has a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DeviceInstance {
    /// An output by its key, a surface by its place among its station's surfaces, as `streamdeck/0`.
    pub name: String,
    /// The station whose surface it is; none for an output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
}
