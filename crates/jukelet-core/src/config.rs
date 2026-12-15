//! Configuration: the document model and its validation (ADR 0005).
//!
//! A configuration **document** is plain data in the JSON data model. Hosts read it from YAML; the Embedded
//! variant will read the same model from a binary encoding. [`Document`] is that model as far as it is built,
//! and [`validate`] turns a document into a [`Config`] the node can run, or into the list of everything that
//! is wrong with it. A document is applied whole or not at all.
//!
//! This is the walking skeleton's part of `docs/config-schema.md`: sources, outputs, one station with the profiles
//! that can be chosen on it, profiles with a home screen, and library screens with placements that play an item, open
//! another screen, go back or home, or show what plays or the active profile, laid out automatically or with a fixed
//! variant per grid, and layout templates whose slots the household and each screen choose, and behaviour values at
//! the places of the cascade ([`crate::behaviour`], ADR 0010). What the schema describes and this model does not know
//! yet is refused with an error instead of being ignored, so a document never means less than it says.
//!
//! A configuration is written in several documents in layers; [`layers`] merges them into the one effective
//! document that is read into this model. Change sets are milestone 0.1. [`pack`] says what a content pack's documents
//! may define.

pub mod layers;
pub mod pack;
#[cfg(feature = "schema")]
mod schema;
pub mod templates;

#[cfg(feature = "schema")]
pub use schema::{layer_schema, pack_manifest_schema, pack_schema, schema};

use core::num::NonZeroU16;

use crate::behaviour::{Behaviours, Definitions, Reader};
use crate::collection::{self, CollectionSetup, Rule, Whose};
use crate::counter::Counter;
use crate::gesture::{self, Timings};
use crate::light::{Dim, Light};
use crate::message::{self, Language};
use crate::mode::Mode;
use crate::profile::{Lockout, Profile, ProfileScreens, Profiles};
use crate::progress::FinishedRule;
use crate::request::{self, Request, RequestDocument};
use crate::rules::{
    Action as RuleAction, Condition, Days, Feedback, FeedbackBadge, ItemFilter, Limit, ModeEnd,
    NodeFilter, Overrun, PlayFor, PlaybackEvent, Restriction, Rule as RuleSetup, Rules, Scope,
    Trigger,
};
use crate::series::{Correction, Order, Pattern, SeriesSetup};
use crate::speech::{self, Recording, SpeechDocument, Voice};
use crate::tree::{Defined, TreeSetup};
use crate::volume::LOUDEST;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::ItemType;
use jukelet_domain::layout::{self, Anchor, Direction, Grid, Position, Slots};
use jukelet_domain::screen::{
    Action, Command, Forms, Gestures, Layout, Left, MOST_STEPS, Placement, Replay, Screen, Slot,
    SlotContent, Step, Target, Variant,
};
use jukelet_domain::tile::{Icon, ImageRef, Widget};
use jukelet_domain::tree::NodeAt;
use serde::{Deserialize, Deserializer};

/// The schema version this program reads.
pub const SCHEMA: u32 = 1;

/// A configuration document, as written: the version of the schema it is written in, and sections, most of them maps
/// from the keys of entities to the entities.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Document {
    /// The version of the schema the document is written in.
    #[cfg_attr(feature = "schema", schemars(extend("const" = SCHEMA)))]
    pub schema: u32,
    #[serde(default)]
    pub sources: BTreeMap<ConfigKey, SourceInstance>,
    #[serde(default)]
    pub outputs: BTreeMap<ConfigKey, OutputDocument>,
    /// The integrations: an instance of an integration plugin each, which follows the node and asks it to act through
    /// the application API (F-ACT-12, contract 0.17).
    #[serde(default)]
    pub integrations: BTreeMap<ConfigKey, PluginInstance>,
    #[serde(default)]
    pub stations: BTreeMap<ConfigKey, StationDocument>,
    /// The profiles, by their keys; none is keyed `private`, the word that answers and devices say in place of a
    /// private profile they do not name, or `private-2` and the like, which they say for a second one.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(extend("propertyNames" = { "not": { "pattern": crate::profile::STAND_IN_PATTERN } }))
    )]
    pub profiles: BTreeMap<ConfigKey, ProfileDocument>,
    #[serde(default)]
    pub screens: BTreeMap<ConfigKey, ScreenDocument>,
    /// What holds for the whole household: its layout template, time zone, language, voice and profile, when an item
    /// counts as finished, the times of gestures and of "oops", and whether and how long history is kept.
    #[serde(default)]
    pub household: Option<HouseholdDocument>,
    /// Layout templates, whose slots screens inherit.
    #[serde(default)]
    pub templates: BTreeMap<ConfigKey, TemplateDocument>,
    /// Behaviour values for the whole household, and by item type (F-BEH-1). Values set for a profile, on a screen,
    /// an item or a placement, or by an active mode come before them.
    // The order is that of the rungs of ADR 0010, `behaviour::Rung`.
    #[serde(default)]
    pub behaviours: BehavioursDocument,
    /// Behaviour values for single items, wherever they appear, for everyone and by profile. A placement's values for
    /// the same audience, and an active mode's, come before them.
    #[serde(default)]
    pub items: BTreeMap<ItemId, BehavioursDocument>,
    /// Series made from a source's structure (F-PRG-2, F-PRG-8).
    #[serde(default)]
    pub series: BTreeMap<ConfigKey, SeriesDocument>,
    /// Lists of items the household makes, static or by a rule (F-COL-1).
    #[serde(default)]
    pub collections: BTreeMap<ConfigKey, CollectionDocument>,
    /// The household's rules: standing restrictions, counters and rules with a trigger. A rule may be made from a
    /// template of `rule-templates`, with `template` and `with`.
    // The model reads a rule made from a template as `templates::expand` made it.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<ConfigKey, schema::WrittenRule>")
    )]
    pub rules: BTreeMap<ConfigKey, RuleDocument>,
    /// Rule templates: rules with holes, each with its `parameters` and its `rule`, which a rule of `rules` names with
    /// `template` and fills with `with`.
    // `templates::expand` reads and checks them before the model reads the rules.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<ConfigKey, schema::RuleTemplate>")
    )]
    pub rule_templates: BTreeMap<String, serde_json::Value>,
    /// Trees the household arranges itself, which placements explore (F-EXP-3).
    #[serde(default)]
    pub trees: BTreeMap<ConfigKey, TreeDocument>,
    /// The HTTP requests that rules send (F-ACT-4).
    #[serde(default)]
    pub http_requests: BTreeMap<ConfigKey, RequestDocument>,
    /// Named lists of steps that a press and a rule run (F-ACT-5).
    #[serde(default)]
    pub scenes: BTreeMap<ConfigKey, SceneDocument>,
    /// The voices the node speaks in, and recordings said in place of a text (F-ACT-11).
    #[serde(default)]
    pub speech: Option<SpeechDocument>,
    /// Modes (F-PRF-13): overlays that rules and the API start on a station.
    #[serde(default)]
    pub modes: BTreeMap<ConfigKey, ModeDocument>,
    /// What the household says of the content packs it has, by their ids (F-COL-3).
    #[serde(default)]
    pub packs: BTreeMap<Slug, PackSettingsDocument>,
}

/// What the household says of a content pack it has.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PackSettingsDocument {
    /// The household's source that the pack's items and series of a plugin play from, by the plugin's id. A plugin
    /// not named here plays from the household's only source of it.
    #[serde(default)]
    pub sources: BTreeMap<Slug, ConfigKey>,
}

/// A mode as written: its name, the screens a station shows while it is active there, the first of them its
/// home, its behaviour values, written as the household's are, and its own rules, which bind only where it is active.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ModeDocument {
    pub name: String,
    /// None for the screens of the station's active profile.
    #[serde(default)]
    pub screens: Vec<ConfigKey>,
    #[serde(default)]
    pub behaviours: BehavioursDocument,
    /// The mode's own rules, written as the household's are, which bind only where the mode is active.
    // A mode's rule made from a template is here as `templates::expand` made it.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<ConfigKey, schema::WrittenRule>")
    )]
    pub rules: BTreeMap<ConfigKey, RuleDocument>,
}

/// A scene as written: its steps, in order (F-ACT-5).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SceneDocument {
    pub steps: Vec<SceneStepDocument>,
}

/// A step of a scene as written: an action that a rule does, as `{ do: volume.set, with: { percent: 20 } }`, or
/// `scene.run` with the scene it runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SceneStepDocument {
    #[serde(rename = "do")]
    pub action: String,
    #[serde(default)]
    pub with: Option<RuleWithDocument>,
    // Read only to be refused with the reason: a step does not wait for what fails later (ADR 0035). Not in the
    // schema, which refuses it as an unknown key.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    pub on_error: Option<serde_json::Value>,
}

/// A tree as written: its roots, each a node with its child nodes below it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TreeDocument {
    pub roots: Vec<TreeNodeDocument>,
}

/// A node of a tree as written: a key unique in its tree, a name, and at least one of its child nodes, the items it
/// lists and the nodes of sources' trees whose entries it lists with them, in `order`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TreeNodeDocument {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub children: Vec<TreeNodeDocument>,
    /// Nodes of sources' trees, each written as a placement's `explore` is.
    #[serde(default)]
    pub from: Vec<String>,
    #[serde(default)]
    pub items: Vec<ItemReference>,
    /// `listed`, the default, or `newest`.
    #[serde(default)]
    pub order: Option<String>,
}

impl TreeDocument {
    /// Whether the tree has a node with this key, at any depth.
    fn has(&self, key: &str) -> bool {
        fn within(nodes: &[TreeNodeDocument], key: &str) -> bool {
            (nodes.iter()).any(|node| node.key == key || within(&node.children, key))
        }
        within(&self.roots, key)
    }
}

/// A rule as written: whom it binds, when it holds, what it sets, and the counter it keeps, or with a trigger what it
/// does when the trigger fires.
// A rule written with `template` is made into one of these before it is read (`templates`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RuleDocument {
    /// `household`, or one of `{ profile: … }`, `{ station: … }` and `{ output: <output>/<device> }`.
    pub scope: ScopeDocument,
    /// The condition; without it, the rule holds always.
    #[serde(default, rename = "if")]
    pub condition: Option<ConditionDocument>,
    /// What sets the rule's actions off; without it, the rule sets restrictions.
    #[serde(default)]
    pub when: Option<TriggerDocument>,
    /// What the rule sets while it holds, or with a trigger what it does when the trigger fires: at least one effect.
    pub then: Vec<EffectDocument>,
    /// The counter the rule keeps (F-RULE-1).
    #[serde(default)]
    pub counter: Option<CounterDocument>,
    /// How long an item must be heard before it counts, as `180s`; without it, as soon as it is heard.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = ANY_TIME_PATTERN)))]
    pub grace: Option<String>,
    /// For a trigger of the time of day: `fire` to fire while the time is uncertain, `skip` not to, the default.
    #[serde(default)]
    pub when_uncertain: Option<String>,
    /// For a trigger of the time of day: how late it still fires after a jump of the clock to a trusted time, as
    /// `30m`; not at all without it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_PATTERN)))]
    pub catch_up: Option<String>,
}

/// A rule's trigger as written: exactly one of `time`, `inactivity`, `playback`, `press`, `profile`, `timer` and
/// `webhook`, with the fields that go with it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TriggerDocument {
    /// The household's time of day, as `HH:MM`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = TIME_OF_DAY_PATTERN)))]
    pub time: Option<String>,
    /// With `time`: the days of the week it fires on, as `mon` to `sun`; every day without it.
    #[serde(default)]
    pub days: Option<Vec<String>>,
    /// How long nobody pressed a key of a station while its output played, as `20m`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_ABOVE_ZERO_PATTERN)))]
    pub inactivity: Option<String>,
    /// `started`, `ended` or `stopped`.
    #[serde(default)]
    pub playback: Option<String>,
    /// With `playback`: the items it fires for, with every entry listed through them, as `play: deny` selects them;
    /// every item without them.
    #[serde(default)]
    pub items: Option<Vec<ItemReference>>,
    /// With `playback`: the item types it fires for.
    #[serde(default)]
    pub types: Option<Vec<String>>,
    /// A placement of a screen of the configuration, as `<screen>/<placement>`.
    #[serde(default)]
    pub press: Option<String>,
    /// `switched`.
    #[serde(default)]
    pub profile: Option<String>,
    /// With `profile`: the profile it fires for when a station switches to it; any without it.
    #[serde(default)]
    pub to: Option<ConfigKey>,
    /// The name of a timer that rules start.
    #[serde(default)]
    pub timer: Option<String>,
    /// The name of an incoming webhook, whose token the node's identity data keep.
    #[serde(default)]
    pub webhook: Option<String>,
}

/// A counter as written: its name, unique in the household, its window, and what it counts.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CounterDocument {
    pub name: String,
    /// `day`, the household date.
    pub window: String,
    /// Whether it counts the minutes its items are heard rather than the items.
    #[serde(default)]
    pub counts_time: Option<bool>,
    /// Without it, every item.
    #[serde(default)]
    pub counts: Option<CountsDocument>,
}

/// What a counter counts: the items, with every entry listed through them, and the item types, as `play: deny`
/// selects them, and whether items that start by themselves count.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CountsDocument {
    #[serde(default)]
    pub items: Option<Vec<ItemReference>>,
    #[serde(default)]
    pub types: Option<Vec<String>>,
    /// Whether an item a queue starts by itself counts; it does unless this says `false`.
    #[serde(default)]
    pub automatic_starts: Option<bool>,
}

/// A rule's scope as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum ScopeDocument {
    /// `household`.
    #[cfg_attr(feature = "schema", schemars(extend("const" = "household")))]
    Word(String),
    Named(NamedScopeDocument),
}

/// A scope that names a profile, a station or an output: exactly one of them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(
    feature = "schema",
    schemars(extend("minProperties" = 1, "maxProperties" = 1))
)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct NamedScopeDocument {
    // Written without null in the schema, as the node takes null as no member, which leaves none.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "ConfigKey"))]
    pub profile: Option<ConfigKey>,
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "ConfigKey"))]
    pub station: Option<ConfigKey>,
    /// `<output instance>/<device>`, as a station names its output.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub output: Option<String>,
}

/// A condition as written: exactly one of its fields.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ConditionDocument {
    #[serde(default)]
    pub all: Option<Vec<ConditionDocument>>,
    #[serde(default)]
    pub any: Option<Vec<ConditionDocument>>,
    #[serde(default)]
    pub not: Option<Box<ConditionDocument>>,
    /// The household's time of day from the first, up to the second, as `HH:MM`; over midnight when the second is
    /// earlier.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(inner(regex(pattern = TIME_OF_DAY_PATTERN)), length(equal = 2)))]
    pub time_between: Option<Vec<String>>,
    /// A counter's name: the profile that acts has played at least `at-least` items of it today.
    #[serde(default)]
    pub counter: Option<String>,
    /// With `counter`: how many items.
    // Read wide, so that any whole number out of range is refused with the range.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = u32::MAX)))]
    pub at_least: Option<i64>,
    /// For a counter of time: the profile that acts has heard at least this many minutes of it today.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = u32::MAX)))]
    pub at_least_minutes: Option<i64>,
    /// The mode is active on the station of the command.
    #[serde(default)]
    pub mode: Option<ConfigKey>,
}

/// An effect of a rule as written: a standing restriction (`restrict`) and the feedback shown when it bites, or for a
/// rule with a trigger a one-off action (`do`) and what it is done with (`with`); F-RULE-7 in data.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct EffectDocument {
    #[serde(default)]
    pub restrict: Option<RestrictDocument>,
    /// Without it, a lock for `play: deny` and "max" for `volume.max`.
    #[serde(default)]
    pub feedback: Option<FeedbackDocument>,
    /// The action, as `volume.set`.
    #[serde(default, rename = "do")]
    pub action: Option<String>,
    #[serde(default)]
    pub with: Option<RuleWithDocument>,
}

/// What a rule's action is done with, as written.
// Numbers are read wide, so that one out of range is refused with the range.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RuleWithDocument {
    /// The volume `volume.set` sets, in per cent.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = LOUDEST)))]
    pub percent: Option<i64>,
    /// How far `volume.step` goes.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = -VOLUME_STEP, max = VOLUME_STEP), extend("not" = { "const": 0 })))]
    pub by: Option<i64>,
    /// The item `play` plays.
    #[serde(default)]
    pub item: Option<ItemReference>,
    /// The profile `profile.switch` makes active, or the one that what a rule's `play` plays belongs to (F-SES-9): a
    /// public profile, `active` for the station's active profile or `household` for the household's profile, whatever
    /// set the rule off. Without it, what a rule written for a profile plays is that profile's; what a rule set off by
    /// a person's press plays, directly or through what the press switched, played or stopped, or through a rule such
    /// a press set off, is the station's active profile's; and what any other rule plays is the household's
    /// profile's.
    #[serde(default)]
    pub profile: Option<ConfigKey>,
    /// The timer `timer.start` and `timer.cancel` act on.
    #[serde(default)]
    pub timer: Option<String>,
    /// How long after `timer.start` the timer runs out, as `20m`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_ABOVE_ZERO_PATTERN)))]
    pub after: Option<String>,
    /// The HTTP request `http.request` sends.
    #[serde(default)]
    pub request: Option<ConfigKey>,
    /// The scene `scene.run` runs.
    #[serde(default)]
    pub scene: Option<ConfigKey>,
    /// Over how long `playback.stop` fades out what plays, as `30s`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_PATTERN)))]
    pub fade: Option<String>,
    /// From when `playback.stop` with `after` counts: `start`, the default, or `last-press`.
    #[serde(default)]
    pub from: Option<String>,
    /// The mode `mode.start` starts, or the only one `mode.stop` stops.
    #[serde(default)]
    pub mode: Option<ConfigKey>,
    /// The household's time of day, as `HH:MM`, at which a mode that `mode.start` starts ends by itself.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = TIME_OF_DAY_PATTERN)))]
    pub until: Option<String>,
    /// How long after it starts a mode that `mode.start` starts ends by itself, as `2h`.
    #[serde(default, rename = "for")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_ABOVE_ZERO_PATTERN)))]
    pub lasting: Option<String>,
}

/// A restriction as written: one key, `play`, `volume.max`, `explore` or `unlock`; for `play` the items and types it
/// selects, for `explore` the nodes, and for `unlock` the keys of series.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RestrictDocument {
    #[serde(default)]
    pub play: Option<PlayDocument>,
    /// `deny`: the nodes of trees that `nodes` and `except` select are not explored.
    #[serde(default)]
    pub explore: Option<PlayDocument>,
    /// The nodes `explore` denies, as a placement's `explore` writes them; every node without them.
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    /// The nodes `explore` lets be explored, with everything inside them.
    #[serde(default)]
    pub except: Option<Vec<String>>,
    /// The series whose entries after the first one the profile has not finished are not played.
    #[serde(default)]
    pub unlock: Option<Vec<ConfigKey>>,
    /// The ceiling in per cent.
    // Read wide, so that any whole number out of range is refused with the range.
    #[serde(default, rename = "volume.max")]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = LOUDEST)))]
    pub volume_max: Option<i64>,
    /// The items `play` selects, with every entry the node lists through them.
    #[serde(default)]
    pub items: Option<Vec<ItemReference>>,
    /// The item types `play` selects, as `episode`.
    #[serde(default)]
    pub types: Option<Vec<String>>,
    /// With `play: deny`: how long what plays when the restriction starts to hold goes on, as `5m`, before it fades out
    /// and stops; it is not stopped without it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_PATTERN)))]
    pub overrun: Option<String>,
    /// With `overrun`: over how long it fades out, as `30s`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_PATTERN)))]
    pub fade: Option<String>,
}

/// The value of `play`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum PlayDocument {
    Deny,
}

/// What a restriction shows and says when it bites (F-RULE-5).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FeedbackDocument {
    /// `limit`, `lock` or `max`.
    pub badge: String,
    /// What is said, by language tag: the household's own words.
    #[serde(default)]
    pub say: Option<BTreeMap<String, String>>,
}

/// A collection as written: its name, and either the items it lists (`static`) or the rule that makes them (`smart`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CollectionDocument {
    pub name: String,
    #[serde(default, rename = "static")]
    pub listed: Option<Vec<ItemReference>>,
    #[serde(default)]
    pub smart: Option<SmartDocument>,
    /// Behaviour values for the collection wherever it is placed, for everyone and by profile, as an item's are:
    /// `core.on-enter`, `core.sort`, `core.next`.
    #[serde(default)]
    pub behaviours: BehavioursDocument,
}

/// The rule of a smart collection: one of `latest-children-of`, `random-of` and `favourites-of`, and for the first two
/// how many entries it takes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SmartDocument {
    #[serde(default)]
    pub latest_children_of: Option<ItemReference>,
    #[serde(default)]
    pub random_of: Option<ItemReference>,
    /// A profile, or `profile` for the active profile of the station where the collection is pressed.
    #[serde(default)]
    pub favourites_of: Option<ConfigKey>,
    /// How many entries `latest-children-of` and `random-of` list; 10 without it. `favourites-of` lists every
    /// favourite and takes none.
    // No default in the schema: the value the node takes without it, `collection::LIMIT`, is refused with
    // `favourites-of`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = collection::MOST)))]
    pub limit: Option<usize>,
}

/// A series as written: its name, the recipe it is made by, and the corrections by hand.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SeriesDocument {
    pub name: String,
    pub recipe: RecipeDocument,
    #[serde(default)]
    pub corrections: Vec<CorrectionDocument>,
}

/// The container a series is made from, at its source, and how its entries are ordered.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RecipeDocument {
    pub from: SourceReference,
    /// `source` without it.
    #[serde(default)]
    pub order: Option<OrderDocument>,
    /// The pattern of `order: title-pattern`, such as `S{season}E{episode}`.
    #[serde(default)]
    pub title_pattern: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum OrderDocument {
    Source,
    Number,
    Released,
    TitlePattern,
}

/// A correction of a series' list as written: `{ hide: … }`, `{ rename: …, name: … }` or `{ move: …, after: … }`,
/// each naming entries by identifier or at their source.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum CorrectionDocument {
    Hide(HideDocument),
    Rename(RenameDocument),
    Move(MoveDocument),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HideDocument {
    pub hide: ItemReference,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RenameDocument {
    pub rename: ItemReference,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MoveDocument {
    #[serde(rename = "move")]
    pub moved: ItemReference,
    /// The entry it moves after; to the front without it.
    #[serde(default)]
    pub after: Option<ItemReference>,
}

/// A map of behaviour values as written (ADR 0010): behaviours by their keys (`core.next: none`), and, depending on
/// the place, maps by item type (`album: { … }`) or by profile (`profiles: { mia: { … } }`). It is read with the
/// definitions of the behaviours, which say what each value is.
pub type BehavioursDocument = serde_json::Map<String, serde_json::Value>;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HouseholdDocument {
    /// The layout template of every screen that does not choose its own, while the active profile chooses none
    /// (F-SCR-3).
    #[serde(default)]
    pub layout_template: Option<ConfigKey>,
    /// When an item counts as finished (F-PRG-4): exactly one of `listened-share` and `remaining`.
    #[serde(default)]
    pub finished_rule: Option<FinishedRuleDocument>,
    /// The times of a long and a double press (F-ACT-7).
    #[serde(default)]
    pub gestures: Option<GestureTimesDocument>,
    /// How long after a press "oops" undoes it, from 30 s to 30 min, as `5m` or `90s`; 5 min without it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_PATTERN), extend("default" = schema::oops_within())))]
    pub oops_within: Option<String>,
    /// The household's time zone, by its name in the IANA time zone database: `Europe/Warsaw`. The household date and
    /// times of day are those of this zone; without it, the zone of the system the node runs on.
    // The core has no time zone database: the host checks the name and gives the core the zone's offset with each
    // reading of its clock.
    #[serde(default)]
    pub timezone: Option<String>,
    /// The household's language, as a language tag (`pl`, `en-GB`): the language of a profile that names none.
    #[serde(default)]
    pub language: Option<String>,
    /// The household's voice, by its key in `speech.voices`: the voice of a profile that names none.
    #[serde(default)]
    pub voice: Option<ConfigKey>,
    /// The household's profile, by its key in `profiles`: the owner of what plays when nobody names a profile for it
    /// (F-SES-9). Without it the profile keyed `household` is the household's, and without that the node makes one,
    /// keyed `household`, which sees no screen and is offered on no station.
    // The profile the node makes is `Profile::household`.
    #[serde(default)]
    pub profile: Option<ConfigKey>,
    /// Whether the node keeps history at all (F-STAT-1, NF-PRIV-1): off without it. Profiles keep theirs once it is on,
    /// unless they switch it off.
    #[serde(default)]
    pub history: Option<bool>,
    /// Whether the node also records interactions for statistics (F-STAT-2): off without it, and off without history
    /// whatever it says.
    #[serde(default)]
    pub statistics: Option<bool>,
    /// How long the node keeps history (F-STAT-5).
    #[serde(default)]
    pub retention: Option<RetentionDocument>,
    /// Whether the node keeps a history of the changes of the configuration beside the household's documents, which
    /// lets a change be looked at and taken back (F-CFG-3): on without it. It is not the history of what was
    /// listened to, which `history` switches.
    #[serde(default)]
    pub configuration_history: Option<bool>,
}

/// How long the node keeps history, as written: `90d`, `3y`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RetentionDocument {
    /// How long the records of what was listened to, and of interactions, are kept, or `none` to keep them only until
    /// the totals are made of them; 90 days without it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = DETAIL_PATTERN), extend("default" = schema::retention_detail())))]
    pub detail: Option<String>,
    /// How long the totals made of them are kept, at least as long as `detail`; 3 years without it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = PERIOD_PATTERN), extend("default" = schema::retention_totals())))]
    pub totals: Option<String>,
}

/// The household's times of the gestures, as written: `600ms`, `1s`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct GestureTimesDocument {
    /// How long a key is held before its press is a long one, from 300 ms to 2 s; 600 ms without it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SHORT_TIME_PATTERN), extend("default" = schema::long_press_after())))]
    pub long_press_after: Option<String>,
    /// How soon after a release a second press makes a double press, from 150 to 600 ms; 300 ms without it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SHORT_TIME_PATTERN), extend("default" = schema::double_press_within())))]
    pub double_press_within: Option<String>,
}

/// What a key does for a press, a long and a double press (F-ACT-7, F-ACT-15): one action, or a list of steps.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct GesturesDocument {
    #[serde(default)]
    pub press: Option<BindingDocument>,
    #[serde(default)]
    pub long_press: Option<BindingDocument>,
    #[serde(default)]
    pub double_press: Option<BindingDocument>,
}

/// What a gesture does, as written: one action, `{ action: volume.step, with: { by: 5 } }`, or a list of steps,
/// `[{ do: volume.set, with: { percent: 20 } }, { do: tile.default }]` (F-ACT-15, ADR 0009).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingDocument {
    One(Box<OneActionDocument>),
    Steps(Vec<StepDocument>),
}

impl<'de> Deserialize<'de> for BindingDocument {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Binding;
        impl<'de> serde::de::Visitor<'de> for Binding {
            type Value = BindingDocument;
            fn expecting(&self, formatter: &mut core::fmt::Formatter) -> core::fmt::Result {
                formatter.write_str(
                    "one action as `{ action: …, with: … }`, or a list of steps as `- { do: …, with: … }`",
                )
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                let deserializer = serde::de::value::MapAccessDeserializer::new(map);
                OneActionDocument::deserialize(deserializer)
                    .map(|one| BindingDocument::One(Box::new(one)))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                seq: A,
            ) -> Result<Self::Value, A::Error> {
                let deserializer = serde::de::value::SeqAccessDeserializer::new(seq);
                Vec::<StepDocument>::deserialize(deserializer).map(BindingDocument::Steps)
            }
        }
        deserializer.deserialize_any(Binding)
    }
}

/// One action of a gesture, as a placement writes its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OneActionDocument {
    pub action: ActionDocument,
    #[serde(default)]
    pub with: Option<GestureWithDocument>,
}

/// A step of a list, as rules and scenes write their steps: `{ do: volume.set, with: { percent: 20 } }`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StepDocument {
    #[serde(rename = "do")]
    pub action: ActionDocument,
    #[serde(default)]
    pub with: Option<GestureWithDocument>,
}

/// The arguments of a gesture's action or step, as written: those of a placement's own action, and those of the
/// actions a rule does too.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct GestureWithDocument {
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = -VOLUME_STEP, max = VOLUME_STEP), extend("not" = { "const": 0 })))]
    pub by: Option<i64>,
    #[serde(default)]
    pub replay: Option<ReplayDocument>,
    #[serde(default)]
    pub profile: Option<ConfigKey>,
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = LOUDEST)))]
    pub percent: Option<i64>,
    #[serde(default)]
    pub item: Option<ItemReference>,
    #[serde(default)]
    pub timer: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_ABOVE_ZERO_PATTERN)))]
    pub after: Option<String>,
    #[serde(default)]
    pub request: Option<ConfigKey>,
    #[serde(default)]
    pub scene: Option<ConfigKey>,
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_PATTERN)))]
    pub fade: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    /// The rule of a limit whose count `say.left` says.
    #[serde(default)]
    pub rule: Option<ConfigKey>,
    /// The household's words of `say.left`, by language tag, a form for each plural category.
    #[serde(default)]
    pub say: Option<BTreeMap<String, FormsDocument>>,
}

/// The household's words for a number, as written: a form for each plural category of the language, with `{left}` for
/// the number.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FormsDocument {
    #[serde(default)]
    pub zero: Option<String>,
    #[serde(default)]
    pub one: Option<String>,
    #[serde(default)]
    pub few: Option<String>,
    #[serde(default)]
    pub many: Option<String>,
    #[serde(default)]
    pub other: Option<String>,
}

impl GestureWithDocument {
    /// As a placement's own action takes it, and the first field of a rule's action given, which that one does not
    /// take.
    fn own(&self) -> (WithDocument, Option<&'static str>) {
        let rule = [
            ("item", self.item.is_some()),
            ("timer", self.timer.is_some()),
            ("after", self.after.is_some()),
            ("request", self.request.is_some()),
            ("scene", self.scene.is_some()),
            ("fade", self.fade.is_some()),
            ("from", self.from.is_some()),
            ("rule", self.rule.is_some()),
            ("say", self.say.is_some()),
        ];
        let own = WithDocument {
            by: self.by,
            replay: self.replay,
            profile: self.profile.clone(),
            percent: self.percent,
        };
        (
            own,
            rule.into_iter()
                .find(|(_, given)| *given)
                .map(|(field, _)| field),
        )
    }

    /// As a rule's action takes it; `replay`, which none takes, is said by the caller.
    fn rule(&self) -> RuleWithDocument {
        RuleWithDocument {
            percent: self.percent,
            by: self.by,
            item: self.item.clone(),
            profile: self.profile.clone(),
            timer: self.timer.clone(),
            after: self.after.clone(),
            request: self.request.clone(),
            scene: self.scene.clone(),
            fade: self.fade.clone(),
            from: self.from.clone(),
            mode: None,
            until: None,
            lasting: None,
        }
    }
}

/// The household's rule for a finished item, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FinishedRuleDocument {
    /// The share of the item listened to, above 0 and at most 1, as in `0.9`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = LEAST_SHARE, max = 1)))]
    pub listened_share: Option<serde_json::Number>,
    /// How much of the item may be left, as a time: `30s`, `2m`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_PATTERN)))]
    pub remaining: Option<String>,
}

/// A layout template: fixed slots, each at an anchor, that hold their keys on every page of every screen that has
/// the template.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TemplateDocument {
    #[serde(default)]
    pub slots: BTreeMap<Slug, SlotDocument>,
}

/// A slot holds an `action` or a `widget`, exactly one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SlotDocument {
    /// Where the slot is: a corner, as `top-left`, or a row and a column, as `row 1, last` or `row -1, column -3`,
    /// counted from 1, negative from the end.
    // As `Anchor` reads it.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = layout::ANCHOR_PATTERN)))]
    pub anchor: String,
    #[serde(default)]
    pub action: Option<SlotActionDocument>,
    /// What the action is done with: `by` for `volume.step`.
    #[serde(default)]
    pub with: Option<WithDocument>,
    #[serde(default)]
    pub widget: Option<WidgetDocument>,
    /// The key's own label, as a placement's: in place of the one its action gives, or what its widget shows while it
    /// has nothing to show.
    #[serde(default)]
    pub label: Option<String>,
    /// The key's own icon, as a placement's, in place of the one its action shows; refused where the key shows its
    /// state, as on a placement, and on a paging slot.
    #[serde(default)]
    pub icon: Option<IconDocument>,
    /// What a long and a double press on the slot's key do (F-ACT-7).
    #[serde(default)]
    pub gestures: Option<GesturesDocument>,
}

/// The arguments of an action, as written: `{ by: 5 }` for `volume.step`, `{ replay: after-stop }` for
/// `playback.play-pause`.
// Read wide, so that any whole number out of range is refused with the range rather than with the width of a type.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct WithDocument {
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = -VOLUME_STEP, max = VOLUME_STEP), extend("not" = { "const": 0 })))]
    pub by: Option<i64>,
    #[serde(default)]
    pub replay: Option<ReplayDocument>,
    /// The profile `profile.switch` makes active.
    #[serde(default)]
    pub profile: Option<ConfigKey>,
    /// The volume `volume.set` sets, in per cent.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = LOUDEST)))]
    pub percent: Option<i64>,
}

/// What the key of play and pause plays again, as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ReplayDocument {
    Always,
    AfterStop,
    Never,
}

impl ReplayDocument {
    fn replay(self) -> Replay {
        match self {
            Self::Always => Replay::Always,
            Self::AfterStop => Replay::AfterStop,
            Self::Never => Replay::Never,
        }
    }
}

/// The action of play and pause, from its `with`, which may say only `replay`.
fn play_pause(
    with: Option<&WithDocument>,
    at: &str,
    problem: &mut impl FnMut(String, String),
) -> Option<Action> {
    if with.is_some_and(|with| with.by.is_some()) {
        problem(
            format!("{at}.with.by"),
            "`playback.play-pause` takes `replay` in `with`, not `by`".into(),
        );
        return None;
    }
    for (other, written) in [
        ("profile", with.is_some_and(|with| with.profile.is_some())),
        ("percent", with.is_some_and(|with| with.percent.is_some())),
    ] {
        if written {
            problem(
                format!("{at}.with.{other}"),
                format!("`playback.play-pause` takes `replay` in `with`, not `{other}`"),
            );
            return None;
        }
    }
    let replay = with
        .and_then(|with| with.replay)
        .map_or(Replay::Always, ReplayDocument::replay);
    Some(Action::PlayPause { replay })
}

/// The volume of a `volume.set`, from its `with`, which gives `percent`, from 0 to 100, and nothing else. `at` is where
/// the action is written.
fn volume_set(
    with: Option<&WithDocument>,
    at: &str,
    problem: &mut impl FnMut(String, String),
) -> Option<Action> {
    let percent = match with {
        Some(WithDocument {
            by: None,
            replay: None,
            profile: None,
            percent: Some(percent),
        }) => *percent,
        _ => {
            problem(
                format!("{at}.with"),
                "`volume.set` takes the volume in `with`, as `with: { percent: 20 }`, and nothing else".into(),
            );
            return None;
        }
    };
    match u8::try_from(percent) {
        Ok(percent) if percent <= LOUDEST => Some(Action::VolumeSet { percent }),
        _ => {
            problem(
                format!("{at}.with.percent"),
                format!("a volume is from 0 to {LOUDEST} per cent; found {percent}"),
            );
            None
        }
    }
}

/// The volume settings of a profile, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct VolumeDocument {
    /// The highest volume a press on the volume keys of a station with the profile asks for, in per cent (F-RULE-3).
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = LOUDEST)))]
    pub max: i64,
}

/// Why a key of `playback.play-pause`, on a placement or in a slot, takes no icon: it shows what a press does.
const PLAY_PAUSE_TAKES_NO_ICON: &str =
    "the key of `playback.play-pause` shows what a press does, and takes no icon";

/// Why a key of `favourite.toggle`, on a placement or in a slot, takes no icon: it shows whether what plays is a
/// favourite.
const FAVOURITE_TAKES_NO_ICON: &str =
    "the key of `favourite.toggle` shows whether what plays is a favourite, and takes no icon";

/// The actions of a slot that take `with`, as a problem names them.
const SLOT_ACTIONS_WITH: &str = "`volume.step` and `playback.play-pause`";

/// The actions of a slot's gestures that take `with`, as a problem names them.
const SLOT_GESTURES_WITH: &str = "`volume.step`, `volume.set` and `playback.play-pause`";

/// The actions of a placement that take `with`, as a problem names them.
const PLACEMENT_ACTIONS_WITH: &str =
    "`volume.step`, `volume.set`, `playback.play-pause`, `profile.switch` and `say.left`";

/// How far one press on a volume key goes at most, in points either way.
pub const VOLUME_STEP: i64 = 100;

/// The step of a `volume.step`, if `volume` says the action is one, from its `with`; a `with` of another action, or a
/// step out of range, is a problem. `at` is where the action is written.
fn volume_step(
    volume: bool,
    // The actions that take `with` where this one is written, for the problem of a `with` on another.
    taking: &str,
    with: Option<&WithDocument>,
    at: &str,
    problem: &mut impl FnMut(String, String),
) -> Option<Action> {
    match (volume, with) {
        (true, Some(with))
            if with.replay.is_some() || with.profile.is_some() || with.percent.is_some() =>
        {
            let other = match (with.replay.is_some(), with.profile.is_some()) {
                (true, _) => "replay",
                (_, true) => "profile",
                _ => "percent",
            };
            problem(
                format!("{at}.with.{other}"),
                format!("`volume.step` takes `by` in `with`, not `{other}`"),
            );
            None
        }
        (true, Some(WithDocument { by: None, .. })) => {
            problem(
                format!("{at}.with"),
                "`volume.step` says how far a press goes, as `with: { by: 5 }` or `with: { by: -5 }`".into(),
            );
            None
        }
        (true, Some(WithDocument { by: Some(by), .. }))
            if *by != 0 && (-VOLUME_STEP..=VOLUME_STEP).contains(by) =>
        {
            Some(Action::Volume { by: *by as i8 })
        }
        (true, Some(with)) => {
            let by = with.by.unwrap_or_default();
            problem(
                format!("{at}.with.by"),
                format!(
                    "a volume step is from -{VOLUME_STEP} to {VOLUME_STEP} points, and not 0; found {by}"
                ),
            );
            None
        }
        (true, None) => {
            problem(
                format!("{at}.with"),
                "`volume.step` says how far a press goes, as `with: { by: 5 }` or `with: { by: -5 }`".into(),
            );
            None
        }
        (false, Some(_)) => {
            problem(
                format!("{at}.with"),
                format!("only the actions {taking} take `with`"),
            );
            None
        }
        (false, None) => None,
    }
}

/// Why a `profile.switch` to the private profile `profile` is refused, wherever it is written: a key, a scene or a
/// rule.
fn private_switch(profile: &ConfigKey) -> String {
    format!(
        "the profile '{profile}' is private: only a client of the API with the grant makes it active"
    )
}

/// The profile of a `profile.switch`, from its `with`, which names one and nothing else. `at` is where the action is
/// written. Whether the profile is there and can be chosen on the station is checked with the station.
fn profile_switch(
    with: Option<&WithDocument>,
    at: &str,
    problem: &mut impl FnMut(String, String),
) -> Option<ConfigKey> {
    match with {
        Some(WithDocument {
            by: None,
            replay: None,
            profile: Some(profile),
            percent: None,
        }) => Some(profile.clone()),
        Some(WithDocument {
            profile: Some(_), ..
        }) => {
            problem(
                format!("{at}.with"),
                "`profile.switch` takes `profile` in `with`, and nothing else".into(),
            );
            None
        }
        _ => {
            problem(
                format!("{at}.with"),
                "`profile.switch` names the profile it makes active, as `with: { profile: mia }`"
                    .into(),
            );
            None
        }
    }
}

/// A widget, as written (F-ACT-6): a tile that shows something that changes by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum WidgetDocument {
    /// What the station's output plays of Jukelet's.
    #[serde(rename = "now-playing")]
    NowPlaying,
    /// The station's active profile (F-PRF-7).
    #[serde(rename = "active-profile")]
    ActiveProfile,
}

impl WidgetDocument {
    fn widget(self) -> Widget {
        match self {
            WidgetDocument::NowPlaying => Widget::NowPlaying,
            WidgetDocument::ActiveProfile => Widget::ActiveProfile,
        }
    }
}

/// What a slot of a layout template does, as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum SlotActionDocument {
    #[serde(rename = "nav.back")]
    Back,
    #[serde(rename = "nav.home")]
    Home,
    /// The paging key to the previous page goes here when the content needs paging keys.
    #[serde(rename = "nav.previous-page")]
    PreviousPage,
    /// The paging key to the next page goes here when the content needs paging keys.
    #[serde(rename = "nav.next-page")]
    NextPage,
    #[serde(rename = "volume.step")]
    VolumeStep,
    #[serde(rename = "playback.play-pause")]
    PlayPause,
    #[serde(rename = "profile.switcher")]
    ProfileSwitcher,
    #[serde(rename = "playback.next")]
    Next,
    #[serde(rename = "playback.previous")]
    Previous,
    #[serde(rename = "favourite.toggle")]
    FavouriteToggle,
    #[serde(rename = "playback.oops")]
    Oops,
    #[serde(rename = "say.now-playing")]
    SayNowPlaying,
    #[serde(rename = "say.time")]
    SayTime,
    #[serde(rename = "say.profile")]
    SayProfile,
}

/// The template a screen chooses: a template's key, or `false` for none at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateChoice {
    /// The screen opts out of templates, also of the household's.
    None,
    Template(ConfigKey),
}

impl<'de> Deserialize<'de> for TemplateChoice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Choice;

        impl serde::de::Visitor<'_> for Choice {
            type Value = TemplateChoice;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("the key of a template, or false for none")
            }

            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<TemplateChoice, E> {
                match value {
                    false => Ok(TemplateChoice::None),
                    true => Err(E::invalid_value(serde::de::Unexpected::Bool(true), &self)),
                }
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<TemplateChoice, E> {
                // Quoted as every other key that is refused is (`jukelet_domain::id`).
                (value.parse().map(TemplateChoice::Template))
                    .map_err(|reason| E::custom(format_args!("'{value}': {reason}")))
            }
        }

        deserializer.deserialize_any(Choice)
    }
}

/// An instance of a source plugin: its plugin and settings, and how many requests exploration may make of it a second
/// (A-6).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceInstance {
    pub plugin: Slug,
    /// Settings that only the plugin understands.
    #[serde(default)]
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// How many requests the calls of exploration make of the source a second at most: the trees' and the lists of
    /// entries'. The calls of playback are not counted and never wait.
    #[serde(default = "requests_per_second")]
    pub requests_per_second: NonZeroU16,
    /// The accounts the household has at the source's service, by their keys (F-SRC-10); none for a source that asks
    /// for no sign-in. Which of them a listener hears the source with is the behaviour `core.account.<source>`.
    #[serde(default)]
    pub accounts: BTreeMap<Slug, AccountDocument>,
    /// The account of those whom no value of that behaviour names one for. A source with several accounts names it;
    /// with one account, it is that one.
    #[serde(default)]
    pub default_account: Option<Slug>,
    /// What the household allows the source to change at its service besides reading from it; nothing unless
    /// written. The node never asks a source for a change it is not allowed.
    #[serde(default)]
    pub permissions: BTreeSet<SourcePermission>,
}

/// A change at its service that the household allows a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum SourcePermission {
    /// To mark an item as a favourite of an account and to take the mark away (`set-favourite`), where a profile
    /// wants its favourites at its account too (`core.favourite.to-account`).
    Favourites,
}

impl SourceInstance {
    /// The account of those whom nothing names one for: `default-account`, or the only account; none for a source
    /// without accounts.
    pub fn default_account(&self) -> Option<&Slug> {
        (self.default_account.as_ref()).or_else(|| match self.accounts.len() {
            1 => self.accounts.keys().next(),
            _ => None,
        })
    }
}

/// An account at a source's service, as written: what people call it. Its sign-in is not configuration: the plugin
/// keeps it, and says whether the account is signed in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct AccountDocument {
    /// The account's name for people, as "Kids"; its key without it.
    #[serde(default)]
    pub label: Option<String>,
}

/// The requests a second of a source whose configuration does not say.
pub const REQUESTS_PER_SECOND: NonZeroU16 = NonZeroU16::new(10).unwrap();

fn requests_per_second() -> NonZeroU16 {
    REQUESTS_PER_SECOND
}

/// An instance of an output plugin, as written: the plugin and its settings, and the accounts its devices play
/// sources' items with where they play a service with an account of their own.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OutputDocument {
    pub plugin: Slug,
    /// Settings that only the plugin understands.
    #[serde(default)]
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// For a source with accounts, the account the output's devices play its items with where they play its service
    /// with an account of their own, as a network speaker plays with the account its household added to it (F-OUT-6,
    /// contract 0.15). Without it, the account the configuration gives the source for nobody in particular. A device
    /// that plays the service with the account of whoever listens is not concerned.
    #[serde(default)]
    pub accounts: BTreeMap<ConfigKey, Slug>,
}

/// An instance of an output or an integration plugin.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PluginInstance {
    pub plugin: Slug,
    /// Settings that only the plugin understands.
    #[serde(default)]
    pub settings: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StationDocument {
    /// The control surfaces of the station: an instance of a surface plugin each, with every device it reports.
    // Choosing among a plugin's devices (`match` in the schema draft) is not supported yet.
    #[serde(default)]
    pub surfaces: Vec<PluginInstance>,
    /// `<output instance>/<device>`.
    pub output: String,
    pub default_profile: ConfigKey,
    /// The profiles that can be chosen on the station (F-PRF-9), in the order they are offered; the default profile is
    /// among them. Without it, only the default profile can.
    #[serde(default)]
    pub selectable_profiles: Option<Vec<ConfigKey>>,
    /// How bright the station's surfaces are, in per cent. Without it, and without `dim`, they are left as
    /// they are.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = BRIGHTEST)))]
    pub brightness: Option<u8>,
    /// Dimming the station's surfaces when nobody presses them (F-CS-6).
    #[serde(default)]
    pub dim: Option<DimDocument>,
    /// How much of each edge of its keys a surface of the station does not show, in per cent of a key's side: the
    /// tiles are drawn inside it. Without it, nothing is hidden.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = HIDDEN_EDGE), extend("default" = 0)))]
    pub hidden_edge: Option<u8>,
    /// How many device pixels the images the devices of the station's surfaces are sent are moved, for a device whose
    /// image is off-centre against its key windows. Without it, nothing is moved.
    #[serde(default)]
    pub shift: Option<ShiftDocument>,
    /// How many wrong PINs in a row lock the station's switching to profiles with a PIN, and for how long
    /// (F-PRF-10). Without it, three lock it for five minutes.
    #[serde(default)]
    pub pin_lockout: Option<PinLockoutDocument>,
}

/// A lockout after wrong PINs, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PinLockoutDocument {
    /// Wrong PINs in a row, from 1 to 20.
    // Read wide, so that any whole number out of range is refused with the range.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = MOST_PIN_FAILURES)))]
    pub failures: i64,
    /// How long: a whole number and `s`, `m` or `h`, as in `5m`.
    #[serde(rename = "for")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_ABOVE_ZERO_PATTERN)))]
    pub lasting: String,
}

/// A shift as it is written: `right` and `down` in device pixels, from -8 to 8, negative for left and up, each 0
/// without it, so that a layer above may override either alone.
// Read as wide numbers, so that any whole number out of range is refused with the range rather than with the width of
// a type.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ShiftDocument {
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = -SHIFT, max = SHIFT)))]
    pub right: i64,
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(range(min = -SHIFT, max = SHIFT)))]
    pub down: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DimDocument {
    /// How long without a press: a whole number and `s`, `m` or `h`, as in `90s` or `2m`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_ABOVE_ZERO_PATTERN)))]
    pub after_inactivity: String,
    /// The brightness of a dimmed surface, in per cent.
    pub to: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ProfileDocument {
    pub name: String,
    /// What the active-profile widget shows beside the name.
    #[serde(default)]
    pub icon: Option<IconDocument>,
    /// The screen the profile starts on.
    pub home: ConfigKey,
    /// The profile's language, as a language tag (`pl`); without it, the household's.
    #[serde(default)]
    pub language: Option<String>,
    /// The profile's voice, by its key in `speech.voices`; without it, the household's.
    #[serde(default)]
    pub voice: Option<ConfigKey>,
    /// The ceiling of the volume keys of a station that has this profile (F-RULE-3). Without it, they go up to 100.
    #[serde(default)]
    pub volume: Option<VolumeDocument>,
    /// Behaviour values for this profile, and by item type for it. They come before the household's; values set on a
    /// screen, an item or a placement, or by an active mode, come before them.
    #[serde(default)]
    pub behaviours: BehavioursDocument,
    /// Whether the profile is offered on stations or private (F-PRF-3). Without it, public.
    #[serde(default)]
    pub visibility: Visibility,
    /// Whether a device may switch a station away from this private profile while it is active there (F-PRF-3).
    /// Without it, it may not. Only a private profile takes it: a device always may from a public one.
    #[serde(default)]
    pub allow_switch_back_on_device: Option<bool>,
    /// When a station goes back from this profile to its default (F-PRF-8). Without it, a public profile stays until
    /// someone switches, and a private one goes back after 30 minutes.
    #[serde(default, rename = "return")]
    pub return_to_default: Option<ReturnDocument>,
    /// How the profile is switched to on a device (F-PRF-4).
    #[serde(default)]
    pub switch: Option<SwitchDocument>,
    /// The screens of the library attached to the profile, each by its key or with the placements the profile hides
    /// on it (F-SCR-1). Without it, the profile has every screen of the library. A screen that is not attached is
    /// hidden for the profile, and so is every placement that opens it; its home is among them. Their order is kept
    /// for the panel and is not used yet.
    #[serde(default)]
    pub screens: Option<Vec<AttachedScreenDocument>>,
    /// The profile's layout template, which the screens without one of their own and the screens the node makes have
    /// while the profile is active: between the household's and a screen's own (F-SCR-3). `false` is none,
    /// also not the household's.
    #[serde(default)]
    pub layout_template: Option<TemplateChoice>,
    /// What the profile may do in exploration (F-EXP-6).
    // Of the schema draft's keys only `pin-items` is read.
    #[serde(default)]
    pub exploration: Option<ExplorationDocument>,
    /// Whether the node keeps the profile's history (F-STAT-6), where the household keeps history: on without it,
    /// except for a private profile, which keeps none unless it says `true`. A profile that keeps no history still
    /// keeps its progress, its counts and its favourites.
    #[serde(default)]
    pub history: Option<bool>,
    /// Whether the node records the profile's interactions for statistics, where the household records them and the
    /// profile's history is kept: on without it.
    #[serde(default)]
    pub statistics: Option<bool>,
}

/// What a profile may do in exploration, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ExplorationDocument {
    /// Whether the profile may pin what it finds to a screen of the library: a long press on an item's tile in
    /// exploration then opens the item's menu (F-EXP-6). Without it, it may not.
    #[serde(default)]
    pub pin_items: Option<bool>,
}

/// A screen attached to a profile, as written: its key, or the screen with the placements the profile hides on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachedScreenDocument {
    Screen(ConfigKey),
    Overridden(OverriddenScreenDocument),
}

impl<'de> Deserialize<'de> for AttachedScreenDocument {
    /// A key, or a map read as [`OverriddenScreenDocument`], so that a misspelt field of the map is said by its name.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Attached;

        impl<'de> serde::de::Visitor<'de> for Attached {
            type Value = AttachedScreenDocument;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("the key of a screen, or { screen, hidden-placements }")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                // Quoted as every other key that is refused is (`jukelet_domain::id`).
                (value.parse().map(AttachedScreenDocument::Screen))
                    .map_err(|reason| E::custom(format_args!("'{value}': {reason}")))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                let map = serde::de::value::MapAccessDeserializer::new(map);
                OverriddenScreenDocument::deserialize(map).map(AttachedScreenDocument::Overridden)
            }
        }

        deserializer.deserialize_any(Attached)
    }
}

/// A screen attached to a profile with the placements the profile does without on it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OverriddenScreenDocument {
    pub screen: ConfigKey,
    #[serde(default)]
    pub hidden_placements: Vec<Slug>,
}

/// Whether a profile is offered on stations, as written (F-PRF-3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Visibility {
    /// Offered on the stations that list it.
    #[default]
    Public,
    /// Offered on no station, made active only through the API, and named on no device.
    Private,
}

/// How a profile is switched to on a device, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SwitchDocument {
    /// `required`: a device asks for the profile's PIN, which is not configuration but set with `jukeletd pin` and
    /// kept as a hash in the node's state folder. A private profile takes none, as no device switches to it.
    #[serde(default)]
    pub pin: Option<PinDocument>,
}

/// Whether a profile has a PIN, as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum PinDocument {
    Required,
}

/// The return of a station to its default profile, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ReturnDocument {
    /// How long nobody touches a surface of the station: a whole number and `s`, `m` or `h`, as in `30m` or `4h`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SPAN_ABOVE_ZERO_PATTERN)))]
    pub after_inactivity: String,
    /// Whether the time does not count while the profile's own session on the station's output starts or plays
    /// (F-PRF-12). Without it, it counts.
    #[serde(default)]
    pub stay_while_own_session_plays: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ScreenDocument {
    pub name: String,
    #[serde(default)]
    pub placements: BTreeMap<Slug, PlacementDocument>,
    /// Without it, the layout is automatic.
    #[serde(default)]
    pub layout: Option<LayoutDocument>,
    /// The screen's layout template; without it, the household's.
    #[serde(default)]
    pub template: Option<TemplateChoice>,
    /// Slots of its template the screen does without, each written with `false`. `true` keeps a slot, as having
    /// no entry does.
    #[serde(default)]
    pub slots: BTreeMap<Slug, bool>,
    /// Behaviour values on this screen, for everyone and by profile. They come before the household's and a
    /// profile's; values set on an item or a placement, or by an active mode, come before them.
    #[serde(default)]
    pub behaviours: BehavioursDocument,
}

/// A screen's layout, as written: `automatic`, or `fixed` with a variant per grid.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LayoutDocument {
    #[serde(default)]
    pub mode: LayoutMode,
    /// The variants of a fixed layout, by the grid each is for, written as its columns and rows (`8x4`). A
    /// variant gives placements, by their keys, a key of the first page as `[row, column]`, both counted from 1
    /// from the top left. The variants of an automatic layout are checked and not used, so that a layer above can
    /// turn a fixed layout to automatic with `mode` alone, and dropping that value turns it back.
    #[serde(default)]
    pub variants: Option<BTreeMap<String, BTreeMap<Slug, [u8; 2]>>>,
    /// Where a tile that is placed on the screen by the program goes, as one pinned from exploration (F-SCR-4):
    /// `end`, after the screen's last placement, which is also what holds without it.
    #[serde(default)]
    pub new_placement: Option<NewPlacement>,
}

/// Where a new tile goes on a screen (F-SCR-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum NewPlacement {
    /// After the last placement of the screen.
    #[default]
    End,
}

/// How far after the last placement of a screen a new one is put, by the order they are written with: room for
/// placements a person writes between them later.
pub const ORDER_STEP: i32 = 10;

/// The order of a tile that is new on a screen whose placements have these orders (F-SCR-4): for `end`, after the
/// last of them.
pub fn new_order(rule: NewPlacement, orders: impl IntoIterator<Item = i32>) -> i32 {
    match rule {
        NewPlacement::End => {
            (orders.into_iter().max()).map_or(ORDER_STEP, |last| last.saturating_add(ORDER_STEP))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum LayoutMode {
    #[default]
    Automatic,
    Fixed,
}

/// A placement stands for at most one thing: an `item`, a `collection`, a `series`, the `series-entries` that a press
/// shows, a `screen` that a press opens, a
/// node of a source's tree to `explore`, a bare `action`, or a `widget`, which shows its `label` and `icon` while it
/// has nothing to show.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PlacementDocument {
    #[serde(default)]
    pub order: i32,
    #[serde(default)]
    pub item: Option<ItemReference>,
    /// The key of the screen a press opens.
    #[serde(default)]
    pub screen: Option<ConfigKey>,
    /// The key of the series whose next entry a press plays ("continue series").
    #[serde(default)]
    pub series: Option<ConfigKey>,
    /// The key of a series whose entries a press shows on a screen of their own.
    #[serde(default)]
    pub series_entries: Option<ConfigKey>,
    /// The key of a collection, which the placement shows as an item (F-COL-1).
    #[serde(default)]
    pub collection: Option<ConfigKey>,
    /// A node of a source's tree, `<source>/<node key>`, or the top of the tree, `<source>`, whose screen a press
    /// opens.
    #[serde(default)]
    pub explore: Option<String>,
    #[serde(default)]
    pub action: Option<ActionDocument>,
    /// What the action is done with: `by` for `volume.step`.
    #[serde(default)]
    pub with: Option<GestureWithDocument>,
    #[serde(default)]
    pub widget: Option<WidgetDocument>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub icon: Option<IconDocument>,
    /// Behaviour values on this placement, for everyone and by profile. They come before the item's own for the same
    /// audience, a screen's, a profile's and the household's; an active mode's come before them.
    #[serde(default)]
    pub behaviours: BehavioursDocument,
    /// What a long and a double press on the placement do (F-ACT-7).
    #[serde(default)]
    pub gestures: Option<GesturesDocument>,
}

/// The action of a placement or of a step, as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ActionDocument {
    #[serde(rename = "nav.back")]
    Back,
    #[serde(rename = "nav.home")]
    Home,
    #[serde(rename = "volume.step")]
    VolumeStep,
    /// Sets the volume of the station's output, within its ceiling (F-ACT-15).
    #[serde(rename = "volume.set")]
    VolumeSet,
    /// What the key does without the gesture's binding: a step of a gesture, not a placement's own action.
    #[serde(rename = "tile.default")]
    TileDefault,
    #[serde(rename = "playback.play-pause")]
    PlayPause,
    #[serde(rename = "playback.next")]
    Next,
    #[serde(rename = "playback.previous")]
    Previous,
    /// Makes the profile of its `with` the station's active one (F-PRF-2).
    #[serde(rename = "profile.switch")]
    ProfileSwitch,
    /// Opens the screen of the station's selectable profiles.
    #[serde(rename = "profile.switcher")]
    ProfileSwitcher,
    /// Marks what the station's output plays as a favourite of the active profile, or takes the mark away (F-ACT-14).
    #[serde(rename = "favourite.toggle")]
    FavouriteToggle,
    /// Undoes what the last press that started something on the station changed (F-ACT-3).
    #[serde(rename = "playback.oops")]
    Oops,
    /// Says what the station's output plays (F-ACT-8).
    #[serde(rename = "say.now-playing")]
    SayNowPlaying,
    /// Says the name of the key, as it is drawn (F-ACT-9).
    #[serde(rename = "say.tile-name")]
    SayTileName,
    /// Says the household's time (F-ACT-10).
    #[serde(rename = "say.time")]
    SayTime,
    /// Says who is listening: the station's active profile (F-ACT-10).
    #[serde(rename = "say.profile")]
    SayProfile,
    /// Says how many are left of a limit's count today, in the household's words (F-ACT-10).
    #[serde(rename = "say.left")]
    SayLeft,
    /// Stops what the station's output plays, as a rule's `playback.stop` does.
    // This and the actions after it are those a rule does too, and are read as a rule's are.
    #[serde(rename = "playback.stop")]
    Stop,
    #[serde(rename = "play")]
    Play,
    #[serde(rename = "timer.start")]
    TimerStart,
    #[serde(rename = "timer.cancel")]
    TimerCancel,
    #[serde(rename = "http.request")]
    Request,
    #[serde(rename = "scene.run")]
    SceneRun,
}

impl ActionDocument {
    /// The name of an action that a rule does too, as written; none for the others.
    fn of_rules(self) -> Option<&'static str> {
        match self {
            ActionDocument::Stop => Some("playback.stop"),
            ActionDocument::Play => Some("play"),
            ActionDocument::TimerStart => Some("timer.start"),
            ActionDocument::TimerCancel => Some("timer.cancel"),
            ActionDocument::Request => Some("http.request"),
            ActionDocument::SceneRun => Some("scene.run"),
            _ => None,
        }
    }
}

/// An item, by its Jukelet identifier or by where a source has it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum ItemReference {
    Identifier(ItemId),
    AtSource(SourceReference),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceReference {
    pub source: ConfigKey,
    /// The item's identifier at the source, written as `path` for files and as `uri` for services. Exactly
    /// one of the two.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub uri: Option<String>,
}

/// A placement's icon as written: an emoji, a picture file, or a picture file with an emoji that stands in for it
/// while the picture cannot be had (F-TILE-1). Both are fields of one map, so that a higher layer turns an emoji
/// into a picture with one value, and dropping that value brings the emoji back.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct IconDocument {
    #[serde(default)]
    pub emoji: Option<String>,
    /// A PNG or JPEG file, by its path relative to the folder of the configuration.
    #[serde(default)]
    pub file: Option<String>,
}

/// A configuration that passed validation: what a node runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub sources: BTreeMap<ConfigKey, SourceInstance>,
    pub outputs: BTreeMap<ConfigKey, PluginInstance>,
    /// For each output that names any, the account its devices play a source's items with where they play the
    /// source's service with an account of their own (F-OUT-6): by the output, then by the source.
    pub output_accounts: BTreeMap<ConfigKey, BTreeMap<ConfigKey, Slug>>,
    /// The integrations, by their keys (F-ACT-12).
    pub integrations: BTreeMap<ConfigKey, PluginInstance>,
    /// The stations, in the order of their keys; there is at least one (ADR 0013).
    pub stations: Vec<Station>,
    /// Every profile of the household, offered on a station or not, by key (F-SES-1).
    pub profiles: BTreeMap<ConfigKey, Profile>,
    /// The household's profile that `household.profile` names, one of `profiles` (F-SES-9); nothing where it names
    /// none, and then the profile keyed `household`, or the one the node makes ([`Profile::household`]), is the
    /// household's.
    pub household_profile: Option<ConfigKey>,
    /// The screens, with every item reference resolved to an identifier.
    pub screens: BTreeMap<ConfigKey, Screen>,
    /// The items that placements refer to at a source, each once. The host asks the sources for them.
    pub items: Vec<ItemAtSource>,
    /// The behaviours the node knows and every value the configuration sets (ADR 0010).
    pub behaviours: Behaviours,
    /// The slots of the household's layout template, which the screens the node makes have, as a library screen
    /// without a template of its own has them.
    pub household_slots: Vec<Slot>,
    /// When an item counts as finished (F-PRG-4): the household's `finished-rule`, nine tenths listened to without it.
    pub finished_rule: FinishedRule,
    /// The household's times of a long and a double press (D59).
    pub gestures: Timings,
    /// The series, in the order of their keys.
    pub series: Vec<SeriesSetup>,
    /// The collections, in the order of their keys (F-COL-1).
    pub collections: Vec<CollectionSetup>,
    /// The rules, in the order of their keys (ADR 0009).
    pub rules: Rules,
    /// The trees of the configuration, in the order of their keys (F-EXP-3).
    pub trees: Vec<TreeSetup>,
    /// The household's time zone as written, `Europe/Warsaw`; nothing for the system's (ADR 0018).
    pub timezone: Option<String>,
    /// The HTTP requests that rules send, by their keys (F-ACT-4).
    pub requests: BTreeMap<ConfigKey, Request>,
    /// The voices the node speaks in, by their keys (F-ACT-11).
    pub voices: BTreeMap<ConfigKey, Voice>,
    /// The recordings said instead of texts, by the language and the text, without the spaces around it (F-ACT-11).
    pub recordings: BTreeMap<(Language, String), Recording>,
    /// The modes, in the order of their keys (F-PRF-13, D157).
    pub modes: Vec<Mode>,
    /// The scenes, a pack's among them, by their keys (F-ACT-5): each the actions of its steps, with the scenes it runs
    /// in their places, which the API's `scene.run` runs.
    pub scenes: BTreeMap<ConfigKey, Vec<RuleAction>>,
    /// The household's switches of history and statistics and how long history is kept (F-STAT-1, F-STAT-5). Each
    /// profile has the switches that apply to it ([`Profile::history`], [`Profile::statistics`]).
    pub history: HistorySettings,
    /// Whether the node keeps a history of the changes of the configuration (ADR 0044).
    pub configuration_history: bool,
}

impl Config {
    /// The HTTP requests that a press of a key can send: those its key sends, by what it stands for or by a step of
    /// its list, a scene's steps included, and those that the rules a press on its placement sets off send, whatever
    /// their conditions and modes say then.
    pub fn requests_on_keys(&self) -> BTreeSet<ConfigKey> {
        fn target(done: &Target, found: &mut BTreeSet<ConfigKey>) {
            match done {
                Target::Command(Command::Request(request)) => {
                    found.insert(request.clone());
                }
                Target::Steps(steps) => {
                    for step in steps {
                        if let Step::Do(done) = step {
                            target(done, found);
                        }
                    }
                }
                _ => {}
            }
        }
        fn actions(done: &[RuleAction], found: &mut BTreeSet<ConfigKey>) {
            for action in done {
                match action {
                    RuleAction::Command(Command::Request(request)) => {
                        found.insert(request.clone());
                    }
                    RuleAction::Scene { steps, .. } => actions(steps, found),
                    _ => {}
                }
            }
        }
        fn bound(gestures: &Gestures<Target>) -> impl Iterator<Item = &Target> {
            [
                &gestures.press,
                &gestures.long_press,
                &gestures.double_press,
            ]
            .into_iter()
            .flatten()
        }
        let mut found = BTreeSet::new();
        for screen in self.screens.values() {
            for placement in screen.placements() {
                for done in placement.target.iter().chain(bound(&placement.gestures)) {
                    target(done, &mut found);
                }
            }
        }
        let slots = (self.screens.values())
            .flat_map(Screen::slots)
            .chain(&self.household_slots);
        for slot in slots {
            for done in bound(&slot.gestures) {
                target(done, &mut found);
            }
        }
        for (_, rule) in self.rules.triggered() {
            let Some(Trigger::Press { screen, placement }) = &rule.trigger else {
                continue;
            };
            let placed = (self.screens.get(screen))
                .is_some_and(|on| on.placements().iter().any(|at| at.key == *placement));
            if placed {
                actions(&rule.actions, &mut found);
            }
        }
        found
    }
}

/// The household's switches of history and statistics, and how long history is kept (F-STAT-1, F-STAT-5, ADR 0017).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistorySettings {
    /// Whether the node keeps history at all; off unless the configuration turns it on (NF-PRIV-1).
    pub history: bool,
    /// Whether the node records interactions for statistics; never without `history`.
    pub statistics: bool,
    /// How long the records of what was listened to, and of interactions, are kept; none to keep them only until the
    /// totals are made of them (ADR 0017).
    pub detail: Option<Period>,
    /// How long the totals made of them are kept: never shorter than `detail`.
    pub totals: Period,
}

impl Default for HistorySettings {
    /// No history, and the periods the household has when it sets none: 90 days of detail and 3 years of totals. The
    /// node does not know the edition of the device it runs on, so detail has the period of the full edition on every
    /// device.
    fn default() -> Self {
        Self {
            history: false,
            statistics: false,
            detail: Some(Period::Days(90)),
            totals: Period::Years(3),
        }
    }
}

/// How long the node keeps a kind of history, counted in household dates (ADR 0018), written `90d` or `3y`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    /// The present household date and the dates before it, this many in all.
    Days(u16),
    /// The household dates since the same date this many years before, the present one among them; for the 29th of
    /// February in a year without one, since the 1st of March.
    Years(u8),
}

impl Period {
    /// The most days a period written in days has: a hundred years of them.
    pub const MOST_DAYS: u16 = 36_525;
    /// The most years a period written in years has.
    pub const MOST_YEARS: u8 = 100;

    /// How long the period is in quarters of a day, a year counted as 365¼ days, to compare periods written in days
    /// and in years.
    fn quarter_days(self) -> u32 {
        match self {
            Self::Days(days) => u32::from(days) * 4,
            Self::Years(years) => u32::from(years) * 1461,
        }
    }

    /// The first household date of the period that ends on `today`, the present one: the period is the dates from it
    /// to `today`. A period of days has that many dates; one of years begins on the same date that many years before,
    /// or on the 1st of March for the 29th of February in a year without one.
    pub fn first_kept(self, today: crate::time::Date) -> crate::time::Date {
        use crate::time::Date;
        match self {
            Self::Days(days) => Date::from_days(today.days() - i32::from(days) + 1),
            Self::Years(years) => {
                let (year, month, day) = today.ymd();
                let year = year - i32::from(years);
                (Date::from_ymd(year, month, day))
                    .or_else(|| Date::from_ymd(year, 3, 1).filter(|_| (month, day) == (2, 29)))
                    // Before the year 0: the first date there is.
                    .unwrap_or(Date::from_days(i32::MIN))
            }
        }
    }

    /// Whether the period is shorter than `other`. Periods of one unit compare by their numbers; a year counts as 365¼
    /// days against a period of days.
    pub fn is_shorter_than(self, other: Period) -> bool {
        match (self, other) {
            (Self::Days(one), Self::Days(other)) => one < other,
            (Self::Years(one), Self::Years(other)) => one < other,
            _ => self.quarter_days() < other.quarter_days(),
        }
    }
}

/// The household's switches of history and statistics and its periods, as `household` writes them, or the defaults
/// where it does not ([`HistorySettings::default`]). Statistics are off without history, whatever they say, so that
/// one layer can switch history off without touching the statistics another one switched on (ADR 0005).
fn history_settings(
    household: Option<&HouseholdDocument>,
    problem: &mut impl FnMut(String, String),
) -> HistorySettings {
    let mut settings = HistorySettings::default();
    let Some(household) = household else {
        return settings;
    };
    settings.history = household.history == Some(true);
    settings.statistics = settings.history && household.statistics == Some(true);
    let retention = household.retention.as_ref();
    let not_a_period = |name: &str, written: &str, problem: &mut dyn FnMut(String, String)| {
        let none = match name {
            "detail" => ", or 'none'",
            _ => "",
        };
        problem(
            format!("household.retention.{name}"),
            format!(
                "a period is a whole number above 0 and 'd' for days or 'y' for years, up to 100 years, as in '90d' \
                 or '3y'{none}; found '{written}'"
            ),
        );
    };
    let mut detail_written = false;
    if let Some(written) = retention.and_then(|retention| retention.detail.as_ref()) {
        detail_written = true;
        match (written.as_str(), period(written)) {
            ("none", _) => settings.detail = None,
            (_, Some(period)) => settings.detail = Some(period),
            (_, None) => {
                not_a_period("detail", written, problem);
                detail_written = false;
            }
        }
    }
    let mut totals_written = false;
    if let Some(written) = retention.and_then(|retention| retention.totals.as_ref()) {
        match period(written) {
            Some(period) => {
                settings.totals = period;
                totals_written = true;
            }
            None => not_a_period("totals", written, problem),
        }
    }
    // Totals are kept at least as long as the detail they are made of (ADR 0017). Said where a period was written, of
    // those that were read.
    if let Some(detail) = settings.detail
        && settings.totals.is_shorter_than(detail)
        && (detail_written || totals_written)
    {
        let at = if totals_written { "totals" } else { "detail" };
        problem(
            format!("household.retention.{at}"),
            format!(
                "totals are kept at least as long as detail; detail is kept for {}, totals for {}",
                period_text(detail),
                period_text(settings.totals)
            ),
        );
    }
    settings
}

/// A period as it is written: `90d`, `3y`.
fn period_text(period: Period) -> String {
    match period {
        Period::Days(days) => format!("{days}d"),
        Period::Years(years) => format!("{years}y"),
    }
}

/// The pattern of a period as [`period`] reads it, for the configuration's JSON Schema: a whole number above 0, and
/// `d` or `y`. How long a period may be is not in it. The zeros in front come first, as in
/// [`SPAN_ABOVE_ZERO_PATTERN`], so that it takes linear time.
pub const PERIOD_PATTERN: &str = "^0*[1-9][0-9]*[dy]$";

/// The pattern of how long detail is kept: a period, as [`PERIOD_PATTERN`], or `none`.
pub const DETAIL_PATTERN: &str = "^(none|0*[1-9][0-9]*[dy])$";

/// Reads a period as `90d` or `3y`: a whole number above 0, and `d` for days or `y` for years, up to a hundred
/// years.
fn period(written: &str) -> Option<Period> {
    let unit = written.chars().last()?;
    let digits = written.strip_suffix(unit)?;
    // Digits only: the number parser would also take a sign.
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    match unit {
        'd' => u16::try_from(number)
            .ok()
            .filter(|days| (1..=Period::MOST_DAYS).contains(days))
            .map(Period::Days),
        'y' => u8::try_from(number)
            .ok()
            .filter(|years| (1..=Period::MOST_YEARS).contains(years))
            .map(Period::Years),
        _ => None,
    }
}

/// A station of the node: a place with its surfaces, its output and the profiles that listen there (ADR 0013).
#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    pub key: ConfigKey,
    pub surfaces: Vec<PluginInstance>,
    /// The output instance and the device of it that the station plays on.
    pub output: ConfigKey,
    pub device: String,
    /// The profiles that can be chosen on the station, with its default, each with its home screen and volume ceiling.
    pub profiles: Profiles,
    /// How bright the station's surfaces are and whether they dim; nothing leaves them as they are.
    pub light: Option<Light>,
    /// How much of each edge of their keys the station's surfaces do not show, in per cent of a key's side, at most
    /// [`HIDDEN_EDGE`].
    pub hidden_edge: u8,
    /// How far the images the devices of the station's surfaces are sent are moved, after the hidden edge. The
    /// rendered tile, and the copy of a surface that clients of the API show, are not moved.
    pub shift: Shift,
}

/// How many device pixels the image a device is sent for a key is moved: to the right and down, negative for left and
/// up, each at most [`SHIFT`] either way. What moves out of the key is cut, and the strip that opens on the other side
/// is the tile's background.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Shift {
    pub right: i16,
    pub down: i16,
}

/// The largest shift a station may write, in pixels each way: a ninth of the side of the smallest key a Stream Deck
/// has (72 pixels) and a twelfth of the XL's. It is meant for a pixel or two of a device that is off-centre; a larger
/// value is more likely a mistake than a device.
pub const SHIFT: i16 = 8;

/// The largest edge of a key, in per cent of its side, that a station may say its surfaces hide. The frame of the
/// live state is 4 per cent wide and a badge stands 6 per cent in; a fifth of the side on each edge leaves three
/// fifths of the key for the tile, and a larger value is more likely a mistake (pixels for per cent) than a window.
pub const HIDDEN_EDGE: u8 = 20;

/// The brightness of a surface at full light, in per cent: the most a station may write, and its brightness without
/// one.
pub const BRIGHTEST: u8 = 100;

/// The most wrong PINs in a row that a station's lockout may wait for; it waits for at least one.
pub const MOST_PIN_FAILURES: u32 = 20;

/// The least share of an item that the household's rule of a finished item may name; a share that rounds to no
/// thousandth would call every item finished as soon as it is left. The most is the whole item, 1.
pub const LEAST_SHARE: f64 = 0.001;

/// An item as a source knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemAtSource {
    /// Derived from the kind of the source and the external identifier (ADR 0020).
    pub id: ItemId,
    pub source: ConfigKey,
    pub external: String,
}

/// Reads an icon written at `at`, or says what is wrong with it. A file that cannot be named keeps the name it was
/// written with, so that the rest of the document is still checked.
fn icon(
    at: &str,
    written: &IconDocument,
    problem: &mut impl FnMut(String, String),
) -> Option<Icon> {
    match written {
        IconDocument {
            emoji: Some(emoji),
            file: None,
        } => Some(Icon::Emoji(emoji.clone())),
        IconDocument {
            emoji,
            file: Some(file),
        } => {
            let file = match picture_file(file) {
                Ok(file) => file,
                Err(message) => {
                    problem(format!("{at}.file"), message);
                    file.clone()
                }
            };
            Some(Icon::Picture {
                image: ImageRef::File(file),
                instead: emoji.clone(),
                as_given: false,
            })
        }
        IconDocument {
            emoji: None,
            file: None,
        } => {
            problem(at.into(), "an icon has an emoji, a file, or both".into());
            None
        }
    }
}

/// The pattern of a short time as [`millis`] reads it, for the configuration's JSON Schema: a whole number and `ms` or
/// `s`. The range of each such time is not in it.
pub const SHORT_TIME_PATTERN: &str = "^[0-9]+(ms|s)$";

/// The pattern of a time that [`millis`] or [`seconds`] reads: a whole number and `ms`, `s`, `m` or `h`.
pub const ANY_TIME_PATTERN: &str = "^[0-9]+(ms|s|m|h)$";

/// A short time as configuration writes it, in milliseconds: a whole number and `ms` or `s`, as in `600ms` or `1s`.
fn millis(written: &str) -> Option<u32> {
    let (digits, factor) = match written.strip_suffix("ms") {
        Some(digits) => (digits, 1),
        None => (written.strip_suffix('s')?, 1000),
    };
    // Digits only: the number parser would also take a sign.
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()?.checked_mul(factor)
}

/// The household's times of the gestures, each within its range (D59), or the defaults where a time is not written or
/// is wrong, which is a problem.
fn gesture_times(
    written: Option<&GestureTimesDocument>,
    problem: &mut impl FnMut(String, String),
) -> Timings {
    let mut timings = Timings::default();
    let Some(written) = written else {
        return timings;
    };
    let times = [
        (
            "long-press-after",
            &written.long_press_after,
            gesture::LONG_PRESS_RANGE,
            &mut timings.long_press_ms,
        ),
        (
            "double-press-within",
            &written.double_press_within,
            gesture::DOUBLE_PRESS_RANGE,
            &mut timings.double_press_ms,
        ),
    ];
    for (name, written, range, into) in times {
        let Some(written) = written else { continue };
        match millis(written) {
            Some(ms) if range.contains(&ms) => *into = ms,
            _ => problem(
                format!("household.gestures.{name}"),
                format!(
                    "a time from {} to {} ms, written as '600ms' or '1s'; found '{written}'",
                    range.start(),
                    range.end()
                ),
            ),
        }
    }
    timings
}

/// What a key does without its gestures, which the step `tile.default` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Own {
    /// Nothing: it shows a label, an icon or a widget, or turns pages.
    Nothing,
    /// Plays, opens, or does an action that keeps the profile.
    Acts,
    /// Ends a list: switches the profile, opens the screen of the profiles, or undoes the last press.
    Last,
}

/// What a key does for its gestures, from what is written at `at`. A slot takes the actions a slot does, and not
/// `profile.switch`, whose profile is checked with the station of a placement. `own` says whether the key does
/// something without its gestures, and what, which the step `tile.default` does.
fn gestures(
    written: Option<&GesturesDocument>,
    at: &str,
    own: Own,
    mut named: Option<&mut Named>,
    switches: &mut Vec<(String, ConfigKey)>,
    problem: &mut impl FnMut(String, String),
) -> Gestures<Target> {
    let Some(written) = written else {
        return Gestures::default();
    };
    let mut bind = |name: &str, binding: &Option<BindingDocument>| {
        let at = format!("{at}.gestures.{name}");
        let named = named.as_deref_mut();
        (binding.as_ref())
            .and_then(|binding| self::binding(binding, &at, own, named, switches, &mut *problem))
    };
    Gestures {
        press: bind("press", &written.press),
        long_press: bind("long-press", &written.long_press),
        double_press: bind("double-press", &written.double_press),
    }
}

/// What a gesture of a placement may name besides its own screen: the configuration, the items found so far, and the
/// scenes (D126). A slot of a template has none of them, and does not do the actions that need them.
struct Named<'a> {
    document: &'a Document,
    items: &'a mut BTreeMap<ItemId, ItemAtSource>,
    scenes: &'a Scenes,
}

/// The target of a gesture written at `at`: its one action, or its list of steps (F-ACT-15, ADR 0009). A list has one
/// to [`MOST_STEPS`] steps, with those of the scenes it runs in their places; after a switch of profile it has none,
/// since every step of a press acts for one profile (D128). Nothing if it is wrong, which is a problem.
fn binding(
    binding: &BindingDocument,
    at: &str,
    own: Own,
    mut named: Option<&mut Named>,
    switches: &mut Vec<(String, ConfigKey)>,
    problem: &mut impl FnMut(String, String),
) -> Option<Target> {
    let steps = match binding {
        BindingDocument::One(one) => {
            let at_scene = format!("{at}.with.scene");
            let one = step(
                one.action,
                one.with.as_ref(),
                at,
                "action",
                own != Own::Nothing,
                named,
                switches,
                problem,
            )?;
            if let Some(index) = switched_before_last(&one) {
                switching_scene(&at_scene, index, problem);
                return None;
            }
            return match <[Step; 1]>::try_from(one) {
                Ok([Step::Do(target)]) => Some(target),
                Ok([Step::Default]) => Some(Target::Steps(vec![Step::Default])),
                Err(steps) => Some(Target::Steps(steps)),
            };
        }
        BindingDocument::Steps(steps) => steps,
    };
    if steps.is_empty() || steps.len() > MOST_STEPS {
        problem(
            at.into(),
            format!(
                "a list has from 1 to {MOST_STEPS} steps; found {}",
                steps.len()
            ),
        );
        return None;
    }
    let mut done = Vec::new();
    let mut wrong = false;
    // Where each written step's own start among the steps done, for a scene that switches before the last.
    let mut starts = Vec::new();
    for (index, written) in steps.iter().enumerate() {
        let at = format!("{at}[{index}]");
        starts.push(done.len());
        let switching = match written.action {
            ActionDocument::ProfileSwitch
            | ActionDocument::ProfileSwitcher
            | ActionDocument::Oops => true,
            ActionDocument::TileDefault => own == Own::Last,
            _ => false,
        };
        if switching && index + 1 < steps.len() {
            problem(
                format!("{at}.do"),
                "a step that switches the profile or undoes a press is the last of its list: every step of a press acts for one profile, and an oops undoes the steps before it"
                    .into(),
            );
            wrong = true;
            continue;
        }
        match step(
            written.action,
            written.with.as_ref(),
            &at,
            "do",
            own != Own::Nothing,
            named.as_deref_mut(),
            switches,
            problem,
        ) {
            Some(steps) => done.extend(steps),
            None => wrong = true,
        }
    }
    if wrong {
        return None;
    }
    if done.len() > MOST_STEPS {
        problem(
            at.into(),
            format!(
                "a list has from 1 to {MOST_STEPS} steps, with those of the scenes it runs; found {}",
                done.len()
            ),
        );
        return None;
    }
    // Only a scene can put a switch of profile before the last step, since a written one before it was refused.
    if let Some(index) = switched_before_last(&done) {
        let written = starts
            .iter()
            .rposition(|start| *start <= index)
            .unwrap_or(0);
        switching_scene(&format!("{at}[{written}].with.scene"), index, problem);
        return None;
    }
    Some(Target::Steps(done))
}

/// The step of `steps` that switches the profile before the last step, if one does.
fn switched_before_last(steps: &[Step]) -> Option<usize> {
    let last = steps.len().checked_sub(1)?;
    (steps.iter().take(last)).position(|step| matches!(step, Step::Do(Target::Profile(_))))
}

/// Says that a scene run at `at` switches the profile at the step `index` of its press, before the last.
fn switching_scene(at: &str, index: usize, problem: &mut impl FnMut(String, String)) {
    problem(
        at.into(),
        format!(
            "the scene switches the profile at step {} of the press, before its last: every step of a press acts for one profile",
            index + 1
        ),
    );
}

/// What a rule does that a press does not.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NotPressed {
    /// It starts or stops a mode: the action's name.
    Mode(&'static str),
    /// It plays for the profile it names, as it is written: a press plays for the station's active profile (ADR 0014).
    PlaysFor(String),
}

/// The steps of a press that do what a rule's action does (D126): a scene's steps in their order. A press does not
/// start or stop a mode (D158), and plays for no other profile than the station's active one (ADR 0014): what it would
/// do of these, if one.
fn press_steps(action: RuleAction) -> Result<Vec<Step>, NotPressed> {
    let target = match action {
        RuleAction::VolumeSet(percent) => Target::Action(Action::VolumeSet { percent }),
        RuleAction::VolumeStep(by) => Target::Action(Action::Volume { by }),
        RuleAction::Play {
            item,
            profile: None,
        } => Target::Item(item),
        RuleAction::Play {
            profile: Some(profile),
            ..
        } => {
            let named = match profile {
                PlayFor::Profile(profile) => profile.to_string(),
                PlayFor::Active => "active".into(),
                PlayFor::Household => "household".into(),
            };
            return Err(NotPressed::PlaysFor(named));
        }
        RuleAction::SwitchProfile(profile) => Target::Profile(profile),
        RuleAction::Command(command) => Target::Command(command),
        RuleAction::Scene { steps, .. } => {
            let mut done = Vec::new();
            for step in steps {
                done.extend(press_steps(step)?);
            }
            return Ok(done);
        }
        RuleAction::StartMode { .. } | RuleAction::StopMode(_) => {
            return Err(NotPressed::Mode(action.name()));
        }
    };
    Ok(vec![Step::Do(target)])
}

/// One action of a gesture or one step of a list, written at `at` with the action's name in `field`: one step, or
/// the steps of a scene it runs. None if it is wrong, which is a problem. A slot of a template, which has no `named`,
/// does not do what a rule does.
#[allow(clippy::too_many_arguments)]
fn step(
    action: ActionDocument,
    with: Option<&GestureWithDocument>,
    at: &str,
    field: &str,
    own: bool,
    named: Option<&mut Named>,
    switches: &mut Vec<(String, ConfigKey)>,
    problem: &mut impl FnMut(String, String),
) -> Option<Vec<Step>> {
    let slot = named.is_none();
    if action == ActionDocument::SayLeft {
        if slot {
            problem(
                format!("{at}.{field}"),
                "a slot of a template does not say what is left of a limit; a placement does"
                    .into(),
            );
            return None;
        }
        let left = say_left(with, at, problem)?;
        return Some(vec![Step::Do(Target::Command(Command::SayLeft(left)))]);
    }
    if let Some(name) = action.of_rules() {
        if let Some(other) = with.and_then(|with| match (&with.rule, &with.say) {
            (Some(_), _) => Some("rule"),
            (_, Some(_)) => Some("say"),
            _ => None,
        }) {
            problem(
                format!("{at}.with.{other}"),
                format!("`{name}` takes no `{other}`"),
            );
            return None;
        }
        let Some(named) = named else {
            problem(
                format!("{at}.{field}"),
                format!("a slot of a template does not do `{name}`; a placement does"),
            );
            return None;
        };
        if with.is_some_and(|with| with.replay.is_some()) {
            problem(
                format!("{at}.with.replay"),
                format!("`{name}` takes no `replay`"),
            );
            return None;
        }
        let with = with.map(GestureWithDocument::rule);
        let (document, scenes) = (named.document, named.scenes);
        let done = rule_action(
            document,
            named.items,
            at,
            name,
            with.as_ref(),
            scenes,
            problem,
        )?;
        let steps = match press_steps(done) {
            Ok(steps) => steps,
            Err(NotPressed::Mode(action)) => {
                problem(
                    format!("{at}.with.scene"),
                    format!(
                        "a press does not do `{action}`, which the scene does: a rule or the API starts and stops a mode"
                    ),
                );
                return None;
            }
            Err(NotPressed::PlaysFor(profile)) if name == "play" => {
                problem(
                    format!("{at}.with.profile"),
                    format!(
                        "a press does not say `profile: {profile}`: it plays for the station's active profile, and \
                         `profile` in `play` is for rules"
                    ),
                );
                return None;
            }
            Err(NotPressed::PlaysFor(profile)) => {
                problem(
                    format!("{at}.with.scene"),
                    format!(
                        "the scene says `profile: {profile}` in a `play`, which a press does not: a press plays for \
                         the station's active profile, and `profile` in `play` is for rules"
                    ),
                );
                return None;
            }
        };
        // A scene's switch of profile is checked with the station, as one written in the list is.
        for step in &steps {
            if let Step::Do(Target::Profile(profile)) = step {
                switches.push((format!("{at}.with.scene"), profile.clone()));
            }
        }
        return Some(steps);
    }
    let with = match with.map(GestureWithDocument::own) {
        Some((_, Some(other))) => {
            problem(
                format!("{at}.with.{other}"),
                format!("this action takes no `{other}`"),
            );
            return None;
        }
        Some((with, None)) => Some(with),
        None => None,
    };
    let with = with.as_ref();
    self::own_step(action, with, at, field, slot, own, switches, problem).map(|step| vec![step])
}

/// One action of a gesture or one step of a list that a placement does of its own, or none and a problem.
#[allow(clippy::too_many_arguments)]
fn own_step(
    action: ActionDocument,
    with: Option<&WithDocument>,
    at: &str,
    field: &str,
    slot: bool,
    own: bool,
    switches: &mut Vec<(String, ConfigKey)>,
    problem: &mut impl FnMut(String, String),
) -> Option<Step> {
    let taking = match slot {
        true => SLOT_GESTURES_WITH,
        false => PLACEMENT_ACTIONS_WITH,
    };
    let plain = match action {
        ActionDocument::Back => Action::Back,
        ActionDocument::Home => Action::Home,
        ActionDocument::Next => Action::Next,
        ActionDocument::Previous => Action::Previous,
        ActionDocument::FavouriteToggle => Action::Favourite,
        ActionDocument::Oops => Action::Oops,
        ActionDocument::SayNowPlaying => Action::SayNowPlaying,
        ActionDocument::SayTileName => Action::SayTileName,
        ActionDocument::SayTime => Action::SayTime,
        ActionDocument::SayProfile => Action::SayProfile,
        ActionDocument::ProfileSwitcher => Action::Switcher,
        ActionDocument::VolumeStep => {
            return volume_step(true, taking, with, at, problem)
                .map(|action| Step::Do(Target::Action(action)));
        }
        ActionDocument::VolumeSet => {
            return volume_set(with, at, problem).map(|action| Step::Do(Target::Action(action)));
        }
        ActionDocument::PlayPause => {
            return play_pause(with, at, problem).map(|action| Step::Do(Target::Action(action)));
        }
        ActionDocument::TileDefault if !own => {
            problem(
                format!("{at}.{field}"),
                "`tile.default` does what the key does without its gestures, and this key does nothing of its own"
                    .into(),
            );
            return None;
        }
        ActionDocument::TileDefault => {
            if with.is_some() {
                problem(
                    format!("{at}.with"),
                    "`tile.default` takes no `with`".into(),
                );
                return None;
            }
            return Some(Step::Default);
        }
        ActionDocument::ProfileSwitch if slot => {
            problem(
                format!("{at}.{field}"),
                "a slot of a template does not switch to a profile; a placement does".into(),
            );
            return None;
        }
        ActionDocument::ProfileSwitch => {
            let profile = profile_switch(with, at, problem)?;
            switches.push((format!("{at}.with.profile"), profile.clone()));
            return Some(Step::Do(Target::Profile(profile)));
        }
        // What a rule does too, and `say.left`, are read by `step`.
        ActionDocument::SayLeft
        | ActionDocument::Stop
        | ActionDocument::Play
        | ActionDocument::TimerStart
        | ActionDocument::TimerCancel
        | ActionDocument::Request
        | ActionDocument::SceneRun => return None,
    };
    // The other actions take no `with`, which `volume_step` says of every action but its own.
    match with {
        Some(_) => {
            volume_step(false, taking, with, at, problem);
            None
        }
        None => Some(Step::Do(Target::Action(plain))),
    }
}

/// What `say.left` says, from its `with` (D111): the rule whose count it counts down, and the household's words by the
/// language of the node's messages their tags name, each with a form for every plural category of the language or
/// `other` in the place of those it does not give, and `{left}` for the number. Whether the rule keeps a counter that its
/// condition compares is checked with the rules ([`check_left`]).
fn say_left(
    with: Option<&GestureWithDocument>,
    at: &str,
    problem: &mut impl FnMut(String, String),
) -> Option<Left> {
    const SHAPE: &str = "`say.left` names a limit's rule and the words that say what is left of it, as `with: { rule: stories-a-day, say: { pl: { one: …, few: …, many: … } } }`";
    let Some(with) = with else {
        problem(format!("{at}.with"), SHAPE.into());
        return None;
    };
    let others = [
        ("by", with.by.is_some()),
        ("replay", with.replay.is_some()),
        ("profile", with.profile.is_some()),
        ("percent", with.percent.is_some()),
        ("item", with.item.is_some()),
        ("timer", with.timer.is_some()),
        ("after", with.after.is_some()),
        ("request", with.request.is_some()),
        ("scene", with.scene.is_some()),
        ("fade", with.fade.is_some()),
        ("from", with.from.is_some()),
    ];
    if let Some((other, _)) = others.into_iter().find(|(_, given)| *given) {
        problem(
            format!("{at}.with.{other}"),
            format!("`say.left` takes `rule` and `say` in `with`, not `{other}`"),
        );
        return None;
    }
    let (Some(rule), Some(written)) = (&with.rule, &with.say) else {
        let missing = if with.rule.is_none() { "rule" } else { "say" };
        problem(format!("{at}.with.{missing}"), SHAPE.into());
        return None;
    };
    let mut say = BTreeMap::new();
    let mut wrong = false;
    for (tag, forms) in written {
        let at = format!("{at}.with.say.{tag}");
        let Some(language) = speech::spoken_language(&at, tag, "words are said", problem) else {
            wrong = true;
            continue;
        };
        let mut bad = false;
        let mut form = |name: &str, written: &Option<String>| -> Option<String> {
            let text = written.as_deref()?.trim();
            let at = format!("{at}.{name}");
            if text.is_empty() {
                problem(at, "the words said are not empty".into());
                bad = true;
                return None;
            }
            let rest = text.replace("{left}", "");
            if rest.contains(['{', '}']) {
                problem(
                    at,
                    "the number is written `{left}`; no other braces are said".into(),
                );
                bad = true;
                return None;
            }
            Some(String::from(text))
        };
        let read = Forms {
            zero: form("zero", &forms.zero),
            one: form("one", &forms.one),
            few: form("few", &forms.few),
            many: form("many", &forms.many),
            other: form("other", &forms.other),
        };
        if bad {
            wrong = true;
            continue;
        }
        let given = |plural: message::Plural| match plural {
            message::Plural::One => read.one.is_some(),
            message::Plural::Few => read.few.is_some(),
            message::Plural::Many => read.many.is_some(),
            message::Plural::Other => read.other.is_some(),
        };
        let needed = message::Plural::of(language);
        let missing: Vec<&str> = (needed.iter())
            .filter(|plural| !given(**plural))
            .map(|plural| plural.name())
            .collect();
        if read.other.is_none() && !missing.is_empty() {
            let all: Vec<&str> = needed.iter().map(|plural| plural.name()).collect();
            let instead = match needed.contains(&message::Plural::Other) {
                true => "",
                false => ", or `other` for those they do not give",
            };
            problem(
                at.clone(),
                format!(
                    "the words in '{language}' give the forms {} of a number{instead}; missing: {}",
                    all.join(", "),
                    missing.join(", ")
                ),
            );
            wrong = true;
            continue;
        }
        let unused = [("few", read.few.is_some()), ("many", read.many.is_some())]
            .into_iter()
            .find(|(name, given)| *given && !needed.iter().any(|plural| plural.name() == *name));
        if let Some((name, _)) = unused {
            problem(
                format!("{at}.{name}"),
                format!("a number in '{language}' has no form `{name}`"),
            );
            wrong = true;
            continue;
        }
        if say.insert(String::from(language.tag()), read).is_some() {
            problem(at, format!("the words in '{language}' are given twice"));
            wrong = true;
        }
    }
    if say.is_empty() && !wrong {
        problem(format!("{at}.with.say"), SHAPE.into());
    }
    (!wrong && !say.is_empty()).then(|| Left {
        rule: rule.clone(),
        say,
    })
}

/// Every `say.left` of the screens' placements names a rule whose condition compares a counter with a count (D111),
/// which [`crate::rules::Rule::threshold`] finds; a problem at the `rule` that names it says so of one that does not, and of
/// one that is not there. A rule left out for a problem of its own has that problem only.
fn check_left(document: &Document, rules: &Rules, problem: &mut impl FnMut(String, String)) {
    let written = |key: &ConfigKey| {
        document.rules.contains_key(key)
            || (document.modes.values()).any(|mode| mode.rules.contains_key(key))
    };
    for (screen, written_screen) in &document.screens {
        for (key, placement) in &written_screen.placements {
            let at = format!("screens.{screen}.placements.{key}");
            let mut found: Vec<(String, Option<&GestureWithDocument>)> = Vec::new();
            if placement.action == Some(ActionDocument::SayLeft) {
                found.push((at.clone(), placement.with.as_ref()));
            }
            let gestures = placement.gestures.iter().flat_map(|gestures| {
                [
                    ("press", &gestures.press),
                    ("long-press", &gestures.long_press),
                    ("double-press", &gestures.double_press),
                ]
            });
            for (name, binding) in gestures {
                let at = format!("{at}.gestures.{name}");
                match binding {
                    Some(BindingDocument::One(one)) if one.action == ActionDocument::SayLeft => {
                        found.push((at, one.with.as_ref()));
                    }
                    Some(BindingDocument::Steps(steps)) => {
                        for (index, step) in steps.iter().enumerate() {
                            if step.action == ActionDocument::SayLeft {
                                found.push((format!("{at}[{index}]"), step.with.as_ref()));
                            }
                        }
                    }
                    _ => {}
                }
            }
            for (at, with) in found {
                // Without a rule, `say_left` said so.
                let Some(named) = with.and_then(|with| with.rule.as_ref()) else {
                    continue;
                };
                let at = format!("{at}.with.rule");
                match (rules.iter()).find(|rule| rule.key == *named) {
                    None if !written(named) => problem(
                        at,
                        format!("`say.left` names the rule '{named}', which there is not"),
                    ),
                    Some(rule) if rule.threshold().is_none() => problem(
                        at,
                        format!(
                            "`say.left` counts down a counter to the count a rule's condition compares it with (`at-least`, not under `not`); the rule '{named}' compares none"
                        ),
                    ),
                    _ => {}
                }
            }
        }
    }
}

/// What a feedback's `say` says, by the language of the node's messages its tags name; a problem for a tag of another
/// language, for words that are empty, and for two tags of one language.
fn words(
    at: &str,
    written: Option<&BTreeMap<String, String>>,
    problem: &mut impl FnMut(String, String),
) -> BTreeMap<Language, String> {
    let mut words = BTreeMap::new();
    for (tag, text) in written.into_iter().flatten() {
        let at = format!("{at}.{tag}");
        let Some(language) = speech::spoken_language(&at, tag, "words are said", problem) else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            problem(at, "the words said are not empty".into());
            continue;
        }
        if words.insert(language, String::from(text)).is_some() {
            problem(at, format!("the words in '{language}' are given twice"));
        }
    }
    words
}

/// Whether a language is written as a language tag: a primary subtag of two or three letters, then subtags of letters
/// and digits after hyphens (`pl`, `en-GB`, `sr-Latn`); a problem at `path` says so where it is not. A language the
/// alphabets do not know is no problem: it searches with the default alphabet, and the host says so (D120).
pub(crate) fn language(
    path: &str,
    written: &str,
    problem: &mut impl FnMut(String, String),
) -> bool {
    let mut subtags = written.split('-');
    let primary = subtags.next().unwrap_or_default();
    let valid = (2..=3).contains(&primary.len())
        && primary
            .chars()
            .all(|character| character.is_ascii_alphabetic())
        && subtags.all(|subtag| {
            (1..=8).contains(&subtag.len())
                && subtag
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        });
    if !valid {
        problem(
            path.into(),
            format!("a language is a language tag, as 'pl' or 'en-GB'; found '{written}'"),
        );
    }
    valid
}

/// The pattern of a time span as [`seconds`] reads it, for the configuration's JSON Schema: a whole number and `s`, `m`
/// or `h`. The range of each span, and that the seconds fit 32 bits, are not in it.
pub const SPAN_PATTERN: &str = "^[0-9]+[smh]$";

/// The pattern of a time span above 0, as [`SPAN_PATTERN`] with a digit other than 0. Written with the zeros in front
/// first, so that a regular expression that backtracks takes linear time over a long text.
pub const SPAN_ABOVE_ZERO_PATTERN: &str = "^0*[1-9][0-9]*[smh]$";

/// A time span as configuration writes it, in seconds: a whole number and `s`, `m` or `h`.
fn seconds(written: &str) -> Option<u32> {
    let unit = written.chars().last()?;
    let digits = written.strip_suffix(unit)?;
    // Digits only: the number parser would also take a sign.
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    let factor = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return None,
    };
    number.checked_mul(factor)
}

/// Reads the layout of a screen, written at `at`, or says everything that is wrong with it.
///
/// A fixed layout has at least one variant. An automatic layout may have variants too, which are checked and not
/// used, so that a layer above the one that arranged a screen by hand can turn it back to automatic with `mode`
/// alone, and back to fixed by dropping that value (ADR 0005). A variant is named after its
/// grid (`8x4`, [`Grid`]'s form) and positions placements of its screen at keys of the grid, each key at most
/// once. It must leave two keys free for paging when the placements it does not position do not fit on the
/// first page, as [`layout::Pinned`] lays them out; otherwise it would not be used.
///
/// The variants of a fixed layout are checked against the slots of the screen's `template` too: a position at a
/// key a slot takes on the variant's grid is refused, so are two slots that hold their keys at one key of that
/// grid, and the slots count among the keys that are not free. The
/// unused variants of an automatic layout are not, so that a higher layer can add a template to the household
/// and turn a screen to the automatic layout in one change.
fn layout(
    at: &str,
    screen: &ScreenDocument,
    written: &LayoutDocument,
    template: Option<(&ConfigKey, &[Slot])>,
) -> Result<Layout, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut problem = |path: String, message: String| problems.push(Problem { path, message });
    let variants = match (written.mode, &written.variants) {
        (LayoutMode::Automatic, None) => return Ok(Layout::Automatic),
        // Kept and not used: one value in a higher layer turns a fixed layout back to automatic.
        (LayoutMode::Automatic, Some(variants)) => variants,
        (LayoutMode::Fixed, Some(variants)) if !variants.is_empty() => variants,
        (LayoutMode::Fixed, _) => {
            problem(
                at.into(),
                "a fixed layout has a variant for at least one grid, such as '8x4'".into(),
            );
            return Err(problems);
        }
    };

    let template = template.filter(|_| written.mode == LayoutMode::Fixed);
    let mut resolved = Vec::new();
    for (name, positions) in variants {
        let at = format!("{at}.variants.{name}");
        let Ok(grid) = name.parse::<Grid>() else {
            problem(
                at,
                format!(
                    "a variant is named after its grid, as its columns and rows, such as '8x4' or '3x2'; \
                     found '{name}'"
                ),
            );
            continue;
        };
        let slots = template.map(|(_, slots)| {
            Slots::on(
                grid,
                slots.iter().map(|slot| (slot.anchor, slot.content.turns())),
            )
        });
        // Two slots that hold their keys at one key of this grid: the later would never be shown here. Paging slots
        // are not counted, as one that loses its key only sends its paging key to the last free key.
        if let Some((template, slots)) = template {
            let mut holding: BTreeMap<usize, &Slug> = BTreeMap::new();
            for slot in slots.iter().filter(|slot| slot.content.turns().is_none()) {
                let Some(key) = slot.anchor.key(grid) else {
                    continue;
                };
                if let Some(first) = holding.get(&key) {
                    let later = &slot.key;
                    let position = grid.position(key).expect("the key is on the grid");
                    let (row, column) = (position.row + 1, position.column + 1);
                    problem(
                        at.clone(),
                        format!(
                            "on this grid the slots '{first}' and '{later}' of the template '{template}' are both \
                             at row {row}, column {column}, and '{later}' would not be shown; move one of them, or \
                             drop one on this screen with `slots: {{ {later}: false }}`"
                        ),
                    );
                    continue;
                }
                holding.insert(key, &slot.key);
            }
        }
        let mut taken: BTreeMap<Position, &Slug> = BTreeMap::new();
        let mut placed = BTreeMap::new();
        for (placement, &[row, column]) in positions {
            let at = format!("{at}.{placement}");
            if !screen.placements.contains_key(placement) {
                problem(at, format!("the screen has no placement '{placement}'"));
                continue;
            }
            let (rows, columns) = (grid.rows(), grid.columns());
            let position = match (row, column) {
                (0, _) | (_, 0) => {
                    problem(
                        at,
                        format!(
                            "a key is written as [row, column], both counted from 1; found [{row}, {column}]"
                        ),
                    );
                    continue;
                }
                (row, _) if row > rows => {
                    problem(
                        at,
                        format!("row {row} is outside the grid {grid}, which has {rows} rows"),
                    );
                    continue;
                }
                (_, column) if column > columns => {
                    problem(
                        at,
                        format!(
                            "column {column} is outside the grid {grid}, which has {columns} columns"
                        ),
                    );
                    continue;
                }
                (row, column) => Position {
                    row: row - 1,
                    column: column - 1,
                },
            };
            // The slot that has the key on this grid, as the layout gives it, so that validation and the core agree.
            let slot = (slots.as_ref().zip(grid.index(position)))
                .and_then(|(on, key)| on.slot_at(key))
                .zip(template)
                .map(|(index, (_, slots))| &slots[index]);
            if let (Some(slot), Some((template, _))) = (slot, template) {
                let name = &slot.key;
                problem(
                    at,
                    format!(
                        "the key at row {row}, column {column} is the slot '{name}' of the template \
                         '{template}' on this grid; give the placement another key, or drop the slot on this \
                         screen with `slots: {{ {name}: false }}`"
                    ),
                );
                continue;
            }
            if let Some(other) = taken.insert(position, placement) {
                problem(
                    at,
                    format!(
                        "the key at row {row}, column {column} is given to '{other}' already; a key shows \
                         one placement"
                    ),
                );
                taken.insert(position, other);
                continue;
            }
            placed.insert(placement.clone(), position);
        }
        let keys = grid.keys();
        let held = slots.as_ref().map_or(0, Slots::held);
        let flowing = screen.placements.len() - placed.len();
        let free = keys - held - placed.len();
        if !layout::fits(keys, held, free, flowing) {
            let message = match template {
                // With no slot holding a key here, the slots are not what leaves too little room.
                Some((template, _)) if held > 0 && keys - held <= 2 => format!(
                    "the slots of the template '{template}' leave {left} of the {keys} keys of this grid, which \
                     the {flowing} placements the variant does not position need for paging keys and for \
                     themselves; drop slots on this screen, or remove the variant",
                    left = keys - held
                ),
                Some((template, _)) if held > 0 => format!(
                    "the variant leaves {free} of its {keys} keys free beside the {held} slots of the template \
                     '{template}', and the {flowing} placements it does not position need more than that; it has \
                     to leave two keys free for turning the pages"
                ),
                _ => format!(
                    "the variant leaves {free} of its {keys} keys free, and the {flowing} placements it does not \
                     position need more than that; it has to leave two keys free for turning the pages"
                ),
            };
            problem(at, message);
        }
        resolved.push(Variant {
            grid,
            positions: placed,
        });
    }
    match written.mode {
        _ if !problems.is_empty() => Err(problems),
        LayoutMode::Automatic => Ok(Layout::Automatic),
        LayoutMode::Fixed => Ok(Layout::Fixed(resolved)),
    }
}

/// Checks the path of a picture file as written; whether the file is there, and is a picture, is the host's to
/// find. The path is checked as [`config_file`] checks one, and names a PNG or JPEG file.
pub(crate) fn picture_file(path: &str) -> Result<String, String> {
    if path.contains("://") {
        return Err(
            "pictures at remote addresses are not read yet; save the picture in the folder of the \
                    configuration and name its file"
                .into(),
        );
    }
    let path = config_file(path, "a picture file")?;
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png" | "jpg" | "jpeg") => Ok(path),
        Some("svg") => Err("SVG pictures are not read yet; save the picture as PNG".into()),
        _ => Err("a picture file is a PNG or JPEG picture, named `.png`, `.jpg` or `.jpeg`".into()),
    }
}

/// Checks the path of a file of the configuration as written, `what` naming the file: whether the file is there is
/// the host's to find. A path is relative to the folder of the configuration, with `/` between folders, and stays
/// inside it: it is not absolute and has no `..`, so that a document, also one a change through the API writes,
/// cannot name a file elsewhere on the machine. Links inside the folder are the host's to check. The path is
/// returned without `.` folders, so that `a.png` and `./a.png` name one file, which is read once.
pub(crate) fn config_file(path: &str, what: &str) -> Result<String, String> {
    let relative = format!(
        "{what} is named by its path relative to the folder of the configuration, with `/` between folders"
    );
    if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return Err(relative);
    }
    if path.split('/').any(|part| part.is_empty() || part == "..") {
        return Err(format!(
            "{relative}, and stays inside it: no `..` and no empty folder names"
        ));
    }
    let parts: Vec<&str> = path.split('/').filter(|part| *part != ".").collect();
    Ok(parts.join("/"))
}

/// What of the library the profile written at `at` sees: the screens attached to it, the placements it hides on them,
/// and the slots of its layout template on the screens without one of their own, which a fixed layout of such a screen
/// is checked against as against the household's.
fn profile_screens(
    at: &str,
    profile: &ProfileDocument,
    document: &Document,
    (household, templates): (Option<&ConfigKey>, &BTreeMap<&ConfigKey, Vec<Slot>>),
    problem: &mut impl FnMut(String, String),
) -> ProfileScreens {
    let mut view = ProfileScreens::default();
    if let Some(attached) = &profile.screens {
        let mut keys = BTreeSet::new();
        for (index, entry) in attached.iter().enumerate() {
            let at = format!("{at}.screens.{index}");
            let (screen, hidden) = match entry {
                AttachedScreenDocument::Screen(screen) => (screen, &[][..]),
                AttachedScreenDocument::Overridden(written) => {
                    (&written.screen, written.hidden_placements.as_slice())
                }
            };
            let Some(written) = document.screens.get(screen) else {
                problem(at, format!("there is no screen '{screen}'"));
                continue;
            };
            if !keys.insert(screen.clone()) {
                problem(
                    at.clone(),
                    format!("the screen '{screen}' is attached already"),
                );
            }
            for placement in hidden {
                if !written.placements.contains_key(placement) {
                    problem(
                        format!("{at}.hidden-placements"),
                        format!("the screen '{screen}' has no placement '{placement}'"),
                    );
                }
            }
            if !hidden.is_empty() {
                let hidden = hidden.iter().cloned();
                view.hidden
                    .entry(screen.clone())
                    .or_default()
                    .extend(hidden);
            }
        }
        let home = &profile.home;
        if document.screens.contains_key(home) && !keys.contains(home) {
            problem(
                format!("{at}.home"),
                format!("the home screen '{home}' is not among the profile's screens; attach it"),
            );
        }
        view.attached = Some(keys);
    }

    // The profile's template, where it is not the household's.
    let chosen = match &profile.layout_template {
        None => return view,
        Some(TemplateChoice::None) => None,
        Some(TemplateChoice::Template(template)) => {
            if !templates.contains_key(template) {
                problem(
                    format!("{at}.layout-template"),
                    format!("there is no template '{template}'"),
                );
                return view;
            }
            Some(template)
        }
    };
    if chosen == household {
        return view;
    }
    let slots = chosen
        .and_then(|chosen| templates.get(chosen))
        .cloned()
        .unwrap_or_default();
    for (key, screen) in &document.screens {
        if screen.template.is_some() || !view.sees(key) {
            continue;
        }
        let kept: Vec<Slot> = (slots.iter())
            .filter(|slot| screen.slots.get(&slot.key) != Some(&false))
            .cloned()
            .collect();
        if let (Some(written), Some(chosen)) = (&screen.layout, chosen) {
            let template = Some((chosen, kept.as_slice()));
            if let Err(found) =
                self::layout(&format!("screens.{key}.layout"), screen, written, template)
            {
                for Problem { path, message } in found {
                    problem(
                        format!("{at}.layout-template"),
                        format!(
                            "on the screen '{key}', which takes the profile's template ({path}): {message}"
                        ),
                    );
                }
            }
        }
        view.slotted.insert(key.clone(), kept);
    }
    view.slots = Some(slots);
    view
}

/// Reads a layout template, written at `at`, into its slots in the order of their keys, or says everything that is
/// wrong with it: an anchor that is not one, two slots at one anchor, and two paging slots for one direction.
fn template(at: &str, written: &TemplateDocument) -> Result<Vec<Slot>, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut problem = |path: String, message: String| problems.push(Problem { path, message });
    let mut anchors: BTreeMap<Anchor, &Slug> = BTreeMap::new();
    let mut paging: BTreeMap<bool, &Slug> = BTreeMap::new();
    let mut slots = Vec::new();
    for (key, slot) in &written.slots {
        let at = format!("{at}.slots.{key}");
        let anchor = match slot.anchor.parse::<Anchor>() {
            Ok(anchor) => anchor,
            Err(error) => {
                let found = &slot.anchor;
                problem(format!("{at}.anchor"), format!("{error}; found '{found}'"));
                continue;
            }
        };
        if let Some(other) = anchors.insert(anchor, key) {
            problem(
                format!("{at}.anchor"),
                format!("the slot '{other}' is at {anchor} already; a key holds one slot"),
            );
            anchors.insert(anchor, other);
            continue;
        }
        let volume = slot.action == Some(SlotActionDocument::VolumeStep);
        let pausing = slot.action == Some(SlotActionDocument::PlayPause);
        let stepped = match pausing {
            true => play_pause(slot.with.as_ref(), &at, &mut problem),
            false => volume_step(
                volume,
                SLOT_ACTIONS_WITH,
                slot.with.as_ref(),
                &at,
                &mut problem,
            ),
        };
        let content = match (slot.action, slot.widget) {
            (Some(SlotActionDocument::Back), None) => SlotContent::Action(Action::Back),
            (Some(SlotActionDocument::Home), None) => SlotContent::Action(Action::Home),
            (Some(SlotActionDocument::ProfileSwitcher), None) => {
                SlotContent::Action(Action::Switcher)
            }
            (Some(SlotActionDocument::Next), None) => SlotContent::Action(Action::Next),
            (Some(SlotActionDocument::Previous), None) => SlotContent::Action(Action::Previous),
            (Some(SlotActionDocument::Oops), None) => SlotContent::Action(Action::Oops),
            (Some(SlotActionDocument::SayNowPlaying), None) => {
                SlotContent::Action(Action::SayNowPlaying)
            }
            (Some(SlotActionDocument::SayTime), None) => SlotContent::Action(Action::SayTime),
            (Some(SlotActionDocument::SayProfile), None) => SlotContent::Action(Action::SayProfile),
            (Some(SlotActionDocument::FavouriteToggle), None) => {
                SlotContent::Action(Action::Favourite)
            }
            (Some(SlotActionDocument::PlayPause), None) => match stepped {
                Some(action) => SlotContent::Action(action),
                None => continue,
            },
            (Some(SlotActionDocument::VolumeStep), None) => match stepped {
                Some(action) => SlotContent::Action(action),
                None => continue,
            },
            (Some(SlotActionDocument::PreviousPage), None) => {
                SlotContent::Paging(Direction::Previous)
            }
            (Some(SlotActionDocument::NextPage), None) => SlotContent::Paging(Direction::Next),
            (None, Some(widget)) => SlotContent::Widget(widget.widget()),
            (None, None) => {
                problem(at, "a slot has an action or a widget".into());
                continue;
            }
            (Some(_), Some(_)) => {
                problem(at, "a slot has an action or a widget, not both".into());
                continue;
            }
        };
        if let SlotContent::Paging(direction) = content {
            // A paging key is a key of the layout, which turns the page whatever the gesture (F-ACT-7).
            if slot.gestures.is_some() {
                problem(
                    format!("{at}.gestures"),
                    "a key to the next or the previous page turns the page and binds no gestures"
                        .into(),
                );
                continue;
            }
            let next = direction == Direction::Next;
            if let Some(other) = paging.insert(next, key) {
                let way = if next { "next" } else { "previous" };
                problem(
                    format!("{at}.action"),
                    format!(
                        "the slot '{other}' is the key to the {way} page already; a template has one"
                    ),
                );
                paging.insert(next, other);
                continue;
            }
        }
        // A paging key shows its arrow and, where the content needs no paging, the key holds content: a label or an icon
        // of its own would never be seen.
        if content.turns().is_some() {
            for (field, written) in [
                ("label", slot.label.is_some()),
                ("icon", slot.icon.is_some()),
            ] {
                if written {
                    problem(
                        format!("{at}.{field}"),
                        format!(
                            "a key to the next or the previous page shows its arrow and takes no {field}"
                        ),
                    );
                }
            }
            if slot.label.is_some() || slot.icon.is_some() {
                continue;
            }
        }
        // As on a placement: the key shows its state, and an icon of its own would never be seen.
        let shown = match slot.action {
            Some(SlotActionDocument::PlayPause) => Some(PLAY_PAUSE_TAKES_NO_ICON),
            Some(SlotActionDocument::FavouriteToggle) => Some(FAVOURITE_TAKES_NO_ICON),
            _ => None,
        };
        if let Some(message) = shown
            && slot.icon.is_some()
        {
            problem(format!("{at}.icon"), message.into());
        }
        let icon = (slot.icon.as_ref())
            .and_then(|written| self::icon(&format!("{at}.icon"), written, &mut problem));
        // A widget shows and a paging key turns pages; only an action is something `tile.default` can do.
        let own = match content {
            SlotContent::Action(Action::Switcher | Action::Oops) => Own::Last,
            SlotContent::Action(_) => Own::Acts,
            SlotContent::Paging(_) | SlotContent::Widget(_) => Own::Nothing,
        };
        slots.push(Slot {
            key: key.clone(),
            anchor,
            content,
            label: slot.label.clone().unwrap_or_default(),
            icon,
            gestures: gestures(
                slot.gestures.as_ref(),
                &at,
                own,
                None,
                &mut Vec::new(),
                &mut problem,
            ),
        });
    }
    match problems.is_empty() {
        true => Ok(slots),
        false => Err(problems),
    }
}

/// `definitions` and, for every source of the document with accounts, the behaviour `core.account.<source>` that
/// names one of them (F-SRC-10), its default the source's `default-account` or its only account. A source whose
/// accounts are not written so that one of them is the default has no such behaviour, and a problem.
fn account_definitions(
    document: &Document,
    definitions: &Definitions,
    problem: &mut impl FnMut(String, String),
) -> Definitions {
    let mut definitions = definitions.clone();
    for (key, source) in &document.sources {
        let at = format!("sources.{key}");
        let accounts: Vec<Slug> = source.accounts.keys().cloned().collect();
        if let Some(named) = &source.default_account
            && !accounts.contains(named)
        {
            problem(
                format!("{at}.default-account"),
                match accounts.is_empty() {
                    true => format!("the source has no accounts; '{named}' is none of `accounts`"),
                    false => format!(
                        "there is no account '{named}'; the source has {}",
                        listed_slugs(&accounts)
                    ),
                },
            );
            continue;
        }
        if accounts.is_empty() {
            continue;
        }
        // The behaviour is named after the source, so the source is the household's own.
        if key.namespace().is_some() {
            problem(
                format!("{at}.accounts"),
                "a source of a pack has no accounts: an account is the household's".into(),
            );
            continue;
        }
        match source.default_account() {
            Some(default) => {
                definitions =
                    definitions.with(crate::behaviour::account(key.name(), &accounts, default));
            }
            None => problem(
                format!("{at}.default-account"),
                format!(
                    "a source with several accounts names the one of those whom nothing names one for, one of \
                     {}",
                    listed_slugs(&accounts)
                ),
            ),
        }
    }
    definitions
}

/// The accounts the outputs play sources' items with where their devices play a service with an account of their own
/// (F-OUT-6), each a source's account: by the output, then by the source; outputs that name none are left out.
fn output_accounts(
    document: &Document,
    problem: &mut impl FnMut(String, String),
) -> BTreeMap<ConfigKey, BTreeMap<ConfigKey, Slug>> {
    let mut named = BTreeMap::new();
    for (output, instance) in &document.outputs {
        let mut accounts = BTreeMap::new();
        for (source, account) in &instance.accounts {
            let at = format!("outputs.{output}.accounts.{source}");
            let Some(written) = document.sources.get(source) else {
                problem(at, no_source(source));
                continue;
            };
            let known: Vec<Slug> = written.accounts.keys().cloned().collect();
            if !known.contains(account) {
                problem(
                    at,
                    match known.is_empty() {
                        true => format!(
                            "the source '{source}' has no accounts; '{account}' is none of them"
                        ),
                        false => format!(
                            "the source '{source}' has no account '{account}'; it has {}",
                            listed_slugs(&known)
                        ),
                    },
                );
                continue;
            }
            accounts.insert(source.clone(), account.clone());
        }
        if !accounts.is_empty() {
            named.insert(output.clone(), accounts);
        }
    }
    named
}

/// "a", "a and b", "a, b and c".
fn listed_slugs(names: &[Slug]) -> String {
    let names: Vec<&str> = names.iter().map(Slug::as_str).collect();
    match names.as_slice() {
        [] => String::new(),
        [only] => (*only).into(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// What is said where a document names `name` as a source and has no source of that key. A pack says it in words of
/// its own, so this is the one place it is worded.
pub(crate) fn no_source(name: impl fmt::Display) -> String {
    format!("there is no source '{name}'")
}

/// What is said where a document names `name` as a source or a tree and has neither of that key, as
/// [`no_source`] is.
pub(crate) fn no_source_or_tree(name: impl fmt::Display) -> String {
    format!("there is no source or tree '{name}'")
}

/// Something wrong with a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where, as the keys that lead to the value: `screens.stories.placements.sam.item.source`.
    pub path: String,
    pub message: String,
}

/// Checks a document as a whole and returns the configuration it describes, or everything that is wrong with
/// it, so that an author can fix a file in one go. Behaviours are read with this program's definitions
/// ([`Definitions::built_in`]).
pub fn validate(document: &Document) -> Result<Config, Vec<Problem>> {
    validate_with(document, &Definitions::built_in())
}

/// [`validate`] with the behaviours of `definitions`: a value of a behaviour that is not among them is refused.
pub fn validate_with(
    document: &Document,
    definitions: &Definitions,
) -> Result<Config, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut problem = |path: String, message: String| problems.push(Problem { path, message });

    if document.schema != SCHEMA {
        let found = document.schema;
        problem(
            "schema".into(),
            format!("this program reads schema {SCHEMA}, the document says {found}"),
        );
    }

    // The accounts of the sources (F-SRC-10), each source's with the behaviour that names one of them.
    let definitions = &account_definitions(document, definitions, &mut problem);

    // Templates, the household's, and the names of all slots, by which screens drop them.
    let mut templates: BTreeMap<&ConfigKey, Vec<Slot>> = BTreeMap::new();
    for (key, written) in &document.templates {
        match template(&format!("templates.{key}"), written) {
            Ok(slots) => {
                templates.insert(key, slots);
            }
            Err(found) => {
                for Problem { path, message } in found {
                    problem(path, message);
                }
            }
        }
    }
    let finished_rule = match (document.household.as_ref())
        .and_then(|household| household.finished_rule.as_ref())
    {
        None => FinishedRule::default(),
        Some(written) => match (
            (written.listened_share.as_ref()).map(|share| share.as_f64().unwrap_or(f64::NAN)),
            written.remaining.as_deref(),
        ) {
            // In thousandths, rounded: `as` truncates.
            // A share that rounds to none would call every item finished as soon as it is left.
            (Some(share), None) if (LEAST_SHARE..=1.0).contains(&share) => {
                FinishedRule::ListenedShare {
                    permille: (share * 1000.0 + 0.5) as u16,
                }
            }
            (Some(share), None) => {
                problem(
                    "household.finished-rule.listened-share".into(),
                    format!("a share is from {LEAST_SHARE} to 1, as in 0.9; found {share}"),
                );
                FinishedRule::default()
            }
            (None, Some(remaining)) => match seconds(remaining) {
                Some(seconds) => FinishedRule::Remaining {
                    ms: u64::from(seconds) * 1000,
                },
                None => {
                    problem(
                        "household.finished-rule.remaining".into(),
                        format!(
                            "a time is a whole number and 's', 'm' or 'h', as in '30s' or '2m'; found '{remaining}'"
                        ),
                    );
                    FinishedRule::default()
                }
            },
            _ => {
                problem(
                    "household.finished-rule".into(),
                    "a rule has exactly one of 'listened-share' and 'remaining'".into(),
                );
                FinishedRule::default()
            }
        },
    };
    let mut gesture_timings = gesture_times(
        (document.household.as_ref()).and_then(|household| household.gestures.as_ref()),
        &mut problem,
    );
    if let Some(written) =
        (document.household.as_ref()).and_then(|household| household.oops_within.as_ref())
    {
        match seconds(written).and_then(|seconds| seconds.checked_mul(1000)) {
            Some(ms) if gesture::OOPS_RANGE.contains(&ms) => gesture_timings.oops_ms = ms,
            _ => problem(
                "household.oops-within".into(),
                format!("a time from 30s to 30m, written as '90s' or '5m'; found '{written}'"),
            ),
        }
    }
    let household =
        (document.household.as_ref()).and_then(|household| household.layout_template.as_ref());
    if let Some(key) = household
        && !document.templates.contains_key(key)
    {
        problem(
            "household.layout-template".into(),
            format!("there is no template '{key}'"),
        );
    }
    let slot_names: BTreeSet<&Slug> = (document.templates.values())
        .flat_map(|template| template.slots.keys())
        .collect();

    // Screens, with their items resolved.
    let mut screens = BTreeMap::new();
    let mut items: BTreeMap<ItemId, ItemAtSource> = BTreeMap::new();
    // Where a placement switches to a profile, and to which, checked with the station.
    let mut switches: Vec<(String, ConfigKey)> = Vec::new();
    // The scenes, which gestures and rules run (D126 to D128).
    let scenes = scenes(document, &mut items, &mut problem);
    for (key, screen) in &document.screens {
        let mut placements = Vec::new();
        for (placement_key, placement) in &screen.placements {
            let at = format!("screens.{key}.placements.{placement_key}");
            let item = match &placement.item {
                None => None,
                Some(ItemReference::Identifier(id)) => Some(*id),
                Some(ItemReference::AtSource(reference)) => {
                    let source = document.sources.get(&reference.source);
                    if source.is_none() {
                        let name = &reference.source;
                        problem(format!("{at}.item.source"), no_source(name));
                    }
                    let external = match (&reference.path, &reference.uri) {
                        (Some(external), None) | (None, Some(external)) => Some(external),
                        _ => {
                            problem(
                                format!("{at}.item"),
                                "an item at a source has either a path or a uri".into(),
                            );
                            None
                        }
                    };
                    source.zip(external).map(|(source, external)| {
                        let id = ItemId::derive(&source.plugin, external);
                        items.entry(id).or_insert_with(|| ItemAtSource {
                            id,
                            source: reference.source.clone(),
                            external: external.clone(),
                        });
                        id
                    })
                }
            };
            if let Some(to) = &placement.screen
                && !document.screens.contains_key(to)
            {
                problem(format!("{at}.screen"), format!("there is no screen '{to}'"));
            }
            if let Some(series) = &placement.series
                && !document.series.contains_key(series)
            {
                problem(
                    format!("{at}.series"),
                    format!("there is no series '{series}'"),
                );
            }
            if let Some(series) = &placement.series_entries
                && !document.series.contains_key(series)
            {
                problem(
                    format!("{at}.series-entries"),
                    format!("there is no series '{series}'"),
                );
            }
            if let Some(collection) = &placement.collection
                && !document.collections.contains_key(collection)
            {
                problem(
                    format!("{at}.collection"),
                    format!("there is no collection '{collection}'"),
                );
            }
            let explored = (placement.explore.as_ref()).and_then(|written| {
                node_reference(document, &format!("{at}.explore"), written, &mut problem)
            });
            let targets = [
                placement.item.is_some(),
                placement.collection.is_some(),
                placement.screen.is_some(),
                placement.series.is_some(),
                placement.series_entries.is_some(),
                placement.explore.is_some(),
                placement.action.is_some(),
                placement.widget.is_some(),
            ];
            if targets.into_iter().filter(|&target| target).count() > 1 {
                problem(
                    at.clone(),
                    "a placement has an item, a collection, a screen, a series, the entries of a series, a node to explore, an action or a widget, not several"
                        .into(),
                );
            }
            let volume = placement.action == Some(ActionDocument::VolumeStep);
            // A field of a rule's action is said here, unless the action is one, which is said below.
            let written = placement.with.as_ref().map(GestureWithDocument::own);
            let of_rules = placement
                .action
                .and_then(ActionDocument::of_rules)
                .is_some();
            let left = placement.action == Some(ActionDocument::SayLeft);
            if let Some((_, Some(other))) = &written
                && !of_rules
                && !left
            {
                problem(
                    format!("{at}.with.{other}"),
                    format!("this action takes no `{other}`"),
                );
            }
            let with = written.as_ref().map(|(with, _)| with);
            let (stepped, switched) = match placement.action {
                Some(ActionDocument::PlayPause) => (play_pause(with, &at, &mut problem), None),
                Some(ActionDocument::VolumeSet) => (volume_set(with, &at, &mut problem), None),
                // Its `with` is read with the target.
                Some(ActionDocument::SayLeft) => (None, None),
                Some(ActionDocument::TileDefault) => {
                    problem(
                        format!("{at}.action"),
                        "`tile.default` is a step of a gesture: what the key does without it"
                            .into(),
                    );
                    (None, None)
                }
                Some(ActionDocument::ProfileSwitch) => {
                    let profile = profile_switch(with, &at, &mut problem);
                    if let Some(profile) = &profile {
                        switches.push((format!("{at}.with.profile"), profile.clone()));
                    }
                    (None, profile)
                }
                _ => (
                    volume_step(volume, PLACEMENT_ACTIONS_WITH, with, &at, &mut problem),
                    None,
                ),
            };
            let target = match (&placement.screen, placement.action, placement.widget) {
                _ if placement.series.is_some() => placement.series.clone().map(Target::Series),
                _ if placement.series_entries.is_some() => {
                    placement.series_entries.clone().map(Target::SeriesEntries)
                }
                _ if placement.explore.is_some() => explored.clone().map(Target::Explore),
                _ if placement.collection.is_some() => {
                    (placement.collection.as_ref()).map(|key| Target::Item(collection::id(key)))
                }
                (Some(to), _, _) => Some(Target::Screen(to.clone())),
                (None, Some(ActionDocument::ProfileSwitch), _) => switched.map(Target::Profile),
                (None, Some(ActionDocument::Back), _) => Some(Target::Action(Action::Back)),
                (None, Some(ActionDocument::Home), _) => Some(Target::Action(Action::Home)),
                (None, Some(ActionDocument::ProfileSwitcher), _) => {
                    Some(Target::Action(Action::Switcher))
                }
                (None, Some(ActionDocument::Next), _) => Some(Target::Action(Action::Next)),
                (None, Some(ActionDocument::Previous), _) => Some(Target::Action(Action::Previous)),
                (None, Some(ActionDocument::Oops), _) => Some(Target::Action(Action::Oops)),
                (None, Some(ActionDocument::SayNowPlaying), _) => {
                    Some(Target::Action(Action::SayNowPlaying))
                }
                (None, Some(ActionDocument::SayTileName), _) => {
                    Some(Target::Action(Action::SayTileName))
                }
                (None, Some(ActionDocument::SayTime), _) => Some(Target::Action(Action::SayTime)),
                (None, Some(ActionDocument::SayProfile), _) => {
                    Some(Target::Action(Action::SayProfile))
                }
                (None, Some(ActionDocument::FavouriteToggle), _) => {
                    Some(Target::Action(Action::Favourite))
                }
                (None, Some(ActionDocument::PlayPause), _) => stepped.map(Target::Action),
                (None, Some(ActionDocument::VolumeStep | ActionDocument::VolumeSet), _) => {
                    stepped.map(Target::Action)
                }
                (None, Some(ActionDocument::TileDefault), _) => None,
                (None, Some(ActionDocument::SayLeft), _) => {
                    say_left(placement.with.as_ref(), &at, &mut problem)
                        .map(|left| Target::Command(Command::SayLeft(left)))
                }
                // What a rule does too is bound to a gesture, so that the key keeps its own look (D126).
                (None, Some(action), _) => {
                    let name = action.of_rules().unwrap_or_default();
                    problem(
                        format!("{at}.action"),
                        format!(
                            "a placement does `{name}` on a gesture, as `gestures: {{ press: {{ action: {name}, with: … }} }}`"
                        ),
                    );
                    None
                }
                (None, None, Some(widget)) => Some(Target::Widget(widget.widget())),
                (None, None, None) => item.map(Target::Item),
            };
            // The key shows what a press does; an icon of its own would never be seen, and a document never means
            // less than it says.
            if placement.action == Some(ActionDocument::PlayPause) && placement.icon.is_some() {
                problem(format!("{at}.icon"), PLAY_PAUSE_TAKES_NO_ICON.into());
            }
            if placement.action == Some(ActionDocument::FavouriteToggle) && placement.icon.is_some()
            {
                problem(format!("{at}.icon"), FAVOURITE_TAKES_NO_ICON.into());
            }
            let icon = (placement.icon.as_ref())
                .and_then(|written| self::icon(&format!("{at}.icon"), written, &mut problem));
            // A key of a profile is named and drawn as the profile is, unless the placement says otherwise. A problem
            // with the profile's icon is said once, where the profile writes it.
            let mut label = placement.label.clone();
            let mut icon = icon;
            // A key into a tree is named after its node, unless the placement says otherwise.
            if let Some(node) = &explored {
                label.get_or_insert_with(|| node.short_name());
            }
            if let Some(Target::Profile(profile)) = &target
                && let Some(written) = document.profiles.get(profile)
            {
                label.get_or_insert_with(|| written.name.clone());
                if icon.is_none() {
                    let mut quiet = |_: String, _: String| {};
                    icon = (written.icon.as_ref())
                        .and_then(|written| self::icon("", written, &mut quiet));
                }
            }
            // As written, so that a target that is wrong is said once, where it is written.
            let own = match placement.action {
                Some(
                    ActionDocument::ProfileSwitch
                    | ActionDocument::ProfileSwitcher
                    | ActionDocument::Oops,
                ) => Own::Last,
                Some(_) => Own::Acts,
                None if placement.item.is_some()
                    || placement.collection.is_some()
                    || placement.screen.is_some()
                    || placement.series.is_some()
                    || placement.series_entries.is_some()
                    || placement.explore.is_some() =>
                {
                    Own::Acts
                }
                None => Own::Nothing,
            };
            placements.push(Placement {
                key: placement_key.clone(),
                order: placement.order,
                label: label.unwrap_or_default(),
                icon,
                target,
                gestures: gestures(
                    placement.gestures.as_ref(),
                    &at,
                    own,
                    Some(&mut Named {
                        document,
                        items: &mut items,
                        scenes: &scenes,
                    }),
                    &mut switches,
                    &mut problem,
                ),
            });
        }
        // The screen's template, or the household's, without the slots the screen drops. A slot that no template
        // has is refused, so that a misspelt name does not leave a slot on the screen; one that only another
        // template has is passed over, so that a higher layer can switch the screen to another template, or opt
        // it out, with one value.
        let chosen = match &screen.template {
            Some(TemplateChoice::None) => None,
            Some(TemplateChoice::Template(template)) => {
                if !document.templates.contains_key(template) {
                    problem(
                        format!("screens.{key}.template"),
                        format!("there is no template '{template}'"),
                    );
                }
                Some(template)
            }
            None => household,
        };
        for name in screen.slots.keys() {
            if !slot_names.contains(name) {
                problem(
                    format!("screens.{key}.slots.{name}"),
                    format!("no template has a slot '{name}'"),
                );
            }
        }
        let slots: Vec<Slot> = (chosen.and_then(|chosen| templates.get(chosen)))
            .map(|slots| {
                (slots.iter())
                    .filter(|slot| screen.slots.get(&slot.key) != Some(&false))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let template = chosen.map(|chosen| (chosen, slots.as_slice()));
        let layout = match &screen.layout {
            Some(written) => {
                self::layout(&format!("screens.{key}.layout"), screen, written, template)
                    .unwrap_or_else(|found| {
                        for Problem { path, message } in found {
                            problem(path, message);
                        }
                        Layout::Automatic
                    })
            }
            None => Layout::Automatic,
        };
        // Keys of a map are distinct, so a screen cannot have two placements with one key.
        if let Ok(resolved) = Screen::new(key.clone(), screen.name.clone(), placements) {
            screens.insert(key.clone(), resolved.with_layout(layout).with_slots(slots));
        }
    }

    let household_language = (document.household.as_ref())
        .and_then(|household| household.language.as_ref())
        .filter(|written| self::language("household.language", written, &mut problem));
    let voices = speech::voices(document.speech.as_ref(), &mut problem);
    let recordings = speech::recordings(document.speech.as_ref(), config_file, &mut problem);
    let written_voices = document.speech.as_ref().map(|speech| &speech.voices);
    let voice = |path: &str, key: &ConfigKey, problem: &mut dyn FnMut(String, String)| {
        let known = written_voices.is_some_and(|voices| voices.contains_key(key));
        if !known {
            problem(
                path.into(),
                format!("there is no voice '{key}' in speech.voices"),
            );
        }
        known
    };
    let household_voice = (document.household.as_ref())
        .and_then(|household| household.voice.as_ref())
        .filter(|key| voice("household.voice", key, &mut problem));
    let history = history_settings(document.household.as_ref(), &mut problem);
    let mut profiles = BTreeMap::new();
    for (key, profile) in &document.profiles {
        if key.namespace().is_none() && crate::profile::stands_in(&key.name().to_string()) {
            problem(
                format!("profiles.{key}"),
                format!(
                    "the key '{key}' is what answers and devices say in place of a private profile they do not \
                     name, as are 'private' and 'private-' with a number, so no profile is keyed so"
                ),
            );
        }
        let icon = (profile.icon.as_ref())
            .and_then(|written| self::icon(&format!("profiles.{key}.icon"), written, &mut problem));
        let volume_ceiling = match &profile.volume {
            Some(VolumeDocument { max }) if (0..=100).contains(max) => *max as u8,
            _ => crate::LOUDEST,
        };
        let mut known = Profile::new(key.clone(), profile.name.clone(), profile.home.clone())
            .with_volume_ceiling(volume_ceiling);
        known.icon = icon;
        let path = format!("profiles.{key}.language");
        known.language = (profile.language.as_ref())
            .filter(|written| self::language(&path, written, &mut problem))
            .or(household_language)
            .cloned();
        let path = format!("profiles.{key}.voice");
        known.voice = (profile.voice.as_ref())
            .filter(|written| voice(&path, written, &mut problem))
            .or(household_voice)
            .cloned();
        let private = profile.visibility == Visibility::Private;
        if let Some(SwitchDocument {
            pin: Some(PinDocument::Required),
        }) = &profile.switch
        {
            // A device asks for the PIN when it switches to the profile, which it never does to a private one.
            match private {
                true => problem(
                    format!("profiles.{key}.switch.pin"),
                    "a private profile asks for no PIN: no device switches to it, and only a client of the API \
                     with the grant makes it active"
                        .into(),
                ),
                false => known = known.with_pin(),
            }
        }
        if let Some(ExplorationDocument {
            pin_items: Some(true),
        }) = &profile.exploration
        {
            known = known.pinning_items();
        }
        if private {
            known = known.kept_private();
        }
        match profile.allow_switch_back_on_device {
            Some(true) if private => known = known.switching_back(),
            Some(_) if !private => problem(
                format!("profiles.{key}.allow-switch-back-on-device"),
                "only a private profile keeps a device from switching away from it; a device always may from a public one"
                    .into(),
            ),
            _ => {}
        }
        if let Some(written) = &profile.return_to_default {
            if written.stay_while_own_session_plays && private {
                problem(
                    format!("profiles.{key}.return.stay-while-own-session-plays"),
                    "a private profile always goes back to the station's default, also while its own session plays"
                        .into(),
                );
            } else if written.stay_while_own_session_plays {
                known = known.staying_while_playing();
            }
            match seconds(&written.after_inactivity).filter(|after| *after > 0) {
                Some(after) => known = known.returning_after(after),
                None => {
                    let written = &written.after_inactivity;
                    problem(
                        format!("profiles.{key}.return.after-inactivity"),
                        format!(
                            "a time is a whole number above 0 and 's', 'm' or 'h', as in '30m' or '4h'; \
                             found '{written}'"
                        ),
                    );
                }
            }
        }
        known = known.with_screens(profile_screens(
            &format!("profiles.{key}"),
            profile,
            document,
            (household, &templates),
            &mut problem,
        ));
        // A profile keeps what the household keeps, unless it switches it off; a private one only where it switches it
        // on (F-STAT-6, threat model 4.8).
        let keeps = match profile.history {
            Some(keeps) => keeps,
            None => profile.visibility != Visibility::Private,
        };
        if history.history && keeps {
            known = known.keeping_history(history.statistics && profile.statistics != Some(false));
        }
        profiles.insert(key.clone(), known);
        if !document.screens.contains_key(&profile.home) {
            let home = &profile.home;
            problem(
                format!("profiles.{key}.home"),
                format!("there is no screen '{home}'"),
            );
        }
        if let Some(VolumeDocument { max }) = &profile.volume
            && !(0..=i64::from(LOUDEST)).contains(max)
        {
            problem(
                format!("profiles.{key}.volume.max"),
                format!("a volume is from 0 to {LOUDEST} per cent; found {max}"),
            );
        }
    }

    // The household's profile is one of the household's profiles, offered on a station or not.
    let household_profile = (document.household.as_ref())
        .and_then(|household| household.profile.clone())
        .filter(|key| {
            let known = document.profiles.contains_key(key);
            if !known {
                problem(
                    "household.profile".into(),
                    format!("there is no profile '{key}'"),
                );
            }
            known
        });

    // The stations, in the order of their keys.
    if document.stations.is_empty() {
        problem("stations".into(), "a node needs a station".into());
    }
    let mut outputs_taken: BTreeMap<(ConfigKey, String), &ConfigKey> = BTreeMap::new();
    let mut stations = Vec::new();
    for (key, station) in &document.stations {
        let built = {
            let at = format!("stations.{key}");
            let output = match station.output.split_once('/') {
                Some((instance, device)) if !device.is_empty() => {
                    match instance.parse::<ConfigKey>() {
                        Ok(instance) if document.outputs.contains_key(&instance) => {
                            Some((instance, device))
                        }
                        _ => {
                            problem(
                                format!("{at}.output"),
                                format!("there is no output '{instance}'"),
                            );
                            None
                        }
                    }
                }
                _ => {
                    let written = &station.output;
                    problem(
                        format!("{at}.output"),
                        format!("an output is written as '<output>/<device>'; found '{written}'"),
                    );
                    None
                }
            };
            let awake = station.brightness.unwrap_or(BRIGHTEST);
            if awake > BRIGHTEST {
                problem(
                    format!("{at}.brightness"),
                    format!("a brightness is from 0 to {BRIGHTEST} per cent; found {awake}"),
                );
            }
            let dim = station.dim.as_ref().and_then(|dim| {
                let after = seconds(&dim.after_inactivity).filter(|after| *after > 0);
                if after.is_none() {
                    let written = &dim.after_inactivity;
                    problem(
                        format!("{at}.dim.after-inactivity"),
                        format!(
                            "a time is a whole number above 0 and 's', 'm' or 'h', as in '90s' or '2m'; \
                             found '{written}'"
                        ),
                    );
                }
                if dim.to >= awake.min(BRIGHTEST) {
                    let to = dim.to;
                    problem(
                        format!("{at}.dim.to"),
                        format!(
                            "a dimmed surface is darker than one in use, which is {awake} per cent; found {to}"
                        ),
                    );
                }
                after.map(|after| Dim { after, to: dim.to })
            });
            let light = (station.brightness.is_some() || station.dim.is_some())
                .then_some(Light { awake, dim });
            let hidden_edge = station.hidden_edge.unwrap_or(0);
            if hidden_edge > HIDDEN_EDGE {
                problem(
                    format!("{at}.hidden-edge"),
                    format!(
                        "a hidden edge is from 0 to {HIDDEN_EDGE} per cent of a key's side; found {hidden_edge}"
                    ),
                );
            }
            let shift = station.shift.as_ref().map_or(Shift::default(), |shift| {
                let mut within = |name: &str, value: i64| {
                    let fits = i16::try_from(value)
                        .ok()
                        .filter(|value| (-SHIFT..=SHIFT).contains(value));
                    if fits.is_none() {
                        problem(
                            format!("{at}.shift.{name}"),
                            format!("a shift is from -{SHIFT} to {SHIFT} pixels; found {value}"),
                        );
                    }
                    fits.unwrap_or(0)
                };
                Shift {
                    right: within("right", shift.right),
                    down: within("down", shift.down),
                }
            });
            let default = &station.default_profile;
            match profiles.get(default) {
                None => problem(
                    format!("{at}.default-profile"),
                    format!("there is no profile '{default}'"),
                ),
                Some(profile) if profile.private => problem(
                    format!("{at}.default-profile"),
                    format!("the profile '{default}' is private, and no station offers it"),
                ),
                Some(_) => {}
            }
            // The profiles that can be chosen on the station: each one there is, once, and the default among them.
            let written =
                (station.selectable_profiles.clone()).unwrap_or_else(|| vec![default.clone()]);
            let mut selectable = Vec::new();
            for (index, chosen) in written.iter().enumerate() {
                let at = format!("{at}.selectable-profiles.{index}");
                if written[..index].contains(chosen) {
                    problem(at, format!("the profile '{chosen}' is listed twice"));
                } else if let Some(profile) =
                    profiles.get(chosen).filter(|profile| !profile.private)
                {
                    selectable.push(profile.clone());
                } else if profiles.contains_key(chosen) {
                    // A private default is said once, at `default-profile`.
                    if station.selectable_profiles.is_some() {
                        problem(
                            at,
                            format!("the profile '{chosen}' is private, and no station offers it"),
                        );
                    }
                } else if station.selectable_profiles.is_some() {
                    // A default profile that is not there is said once, at `default-profile`.
                    problem(at, format!("there is no profile '{chosen}'"));
                }
            }
            if profiles.contains_key(default) && !written.contains(default) {
                problem(
                    format!("{at}.selectable-profiles"),
                    format!(
                        "the station's default profile '{default}' can always be chosen on it; list it too"
                    ),
                );
            }
            let lockout = (station.pin_lockout.as_ref()).map_or(Lockout::default(), |written| {
                let failures = u32::try_from(written.failures)
                    .ok()
                    .filter(|failures| (1..=MOST_PIN_FAILURES).contains(failures));
                if failures.is_none() {
                    problem(
                        format!("{at}.pin-lockout.failures"),
                        format!(
                            "from 1 to {MOST_PIN_FAILURES} wrong PINs in a row; found {}",
                            written.failures
                        ),
                    );
                }
                let seconds = seconds(&written.lasting).filter(|seconds| *seconds > 0);
                if seconds.is_none() {
                    problem(
                        format!("{at}.pin-lockout.for"),
                        format!(
                            "a time is a whole number above 0 and 's', 'm' or 'h', as in '5m'; found '{}'",
                            written.lasting
                        ),
                    );
                }
                Lockout {
                    failures: failures.unwrap_or(1),
                    seconds: seconds.unwrap_or(1),
                }
            });
            let profiles =
                Profiles::new(selectable, default).map(|profiles| profiles.with_lockout(lockout));
            // Two stations would both press play, pause and the volume of one speaker, each with its own active
            // profile and ceiling; a station is the place an output plays in (ADR 0013). The devices are compared as
            // written: a plugin that reads two spellings as one device is not caught here. Only a station that is
            // built takes its output, so that a refused one names no other (found by the review of A5).
            let output = output.filter(|(instance, device)| {
                if profiles.is_none() {
                    return true;
                }
                let taken = (instance.clone(), device.to_string());
                match outputs_taken.get(&taken) {
                    Some(other) => {
                        problem(
                            format!("{at}.output"),
                            format!(
                                "'{}' is the output of the station '{other}' already",
                                station.output
                            ),
                        );
                        false
                    }
                    None => {
                        outputs_taken.insert(taken, key);
                        true
                    }
                }
            });
            output
                .zip(profiles)
                .map(|((instance, device), profiles)| Station {
                    key: key.clone(),
                    surfaces: station.surfaces.clone(),
                    output: instance,
                    device: device.to_string(),
                    profiles,
                    light,
                    hidden_edge,
                    shift,
                })
        };
        stations.extend(built);
    }

    // A key may switch to a profile that a station does not offer, as a screen shared by several stations will: it is
    // marked unavailable there. A profile that is not there at all is a mistake, and so is a private one, which only
    // the API makes active (F-PRF-3).
    for (at, profile) in switches {
        match document.profiles.get(&profile) {
            None => problem(at, format!("there is no profile '{profile}'")),
            Some(written) if written.visibility == Visibility::Private => {
                problem(at, private_switch(&profile))
            }
            Some(_) => {}
        }
    }

    // Behaviour values (ADR 0010), each read with the definition of its behaviour.
    let profile_keys: BTreeSet<&ConfigKey> = document.profiles.keys().collect();
    let mut behaviours = Behaviours::new(definitions.clone());
    let mut reader = Reader {
        definitions,
        profiles: &profile_keys,
        problem: &mut problem,
    };
    behaviours.set_household(reader.household("behaviours", &document.behaviours));
    for (key, profile) in &document.profiles {
        let at = format!("profiles.{key}.behaviours");
        behaviours.set_profile(key.clone(), reader.profile(&at, &profile.behaviours));
    }
    for (key, screen) in &document.screens {
        let at = format!("screens.{key}.behaviours");
        behaviours.set_screen(key.clone(), reader.screen(&at, &screen.behaviours));
        for (placement_key, placement) in &screen.placements {
            let at = format!("screens.{key}.placements.{placement_key}.behaviours");
            let values = reader.placement(&at, &placement.behaviours);
            behaviours.set_placement(key.clone(), placement_key.clone(), values);
        }
    }
    for (item, written) in &document.items {
        behaviours.set_item(*item, reader.item(&format!("items.{item}"), written));
    }
    // A mode's values are written as the household's are, and are above all others where it is active (rung 10).
    for (key, mode) in &document.modes {
        let at = format!("modes.{key}.behaviours");
        behaviours.set_mode(key.clone(), reader.household(&at, &mode.behaviours));
    }
    // A collection's values are those of the item it is.
    for (key, collection) in &document.collections {
        let at = format!("collections.{key}.behaviours");
        behaviours.set_item(
            collection::id(key),
            reader.item(&at, &collection.behaviours),
        );
    }

    let series = series_setups(document, &mut problem);
    let collections = collection_setups(document, &mut items, &mut problem);
    let requests = request::requests(&document.http_requests, &mut problem);
    let rules = rule_setups(document, &mut items, &scenes, &mut problem);
    check_left(document, &rules, &mut problem);
    let trees = tree_setups(document, &mut items, &mut problem);
    let modes = mode_setups(document, &mut problem);
    let output_accounts = output_accounts(document, &mut problem);

    match problems.is_empty() {
        true => Ok(Config {
            sources: document.sources.clone(),
            outputs: (document.outputs.iter())
                .map(|(key, output)| {
                    let instance = PluginInstance {
                        plugin: output.plugin.clone(),
                        settings: output.settings.clone(),
                    };
                    (key.clone(), instance)
                })
                .collect(),
            output_accounts,
            integrations: document.integrations.clone(),
            stations,
            profiles,
            household_profile,
            screens,
            items: items.into_values().collect(),
            behaviours,
            household_slots: (household.and_then(|household| templates.get(household)))
                .cloned()
                .unwrap_or_default(),
            finished_rule,
            gestures: gesture_timings,
            series,
            collections,
            rules,
            trees,
            timezone: (document.household.as_ref())
                .and_then(|household| household.timezone.clone()),
            requests,
            voices,
            recordings,
            modes,
            scenes: (scenes.iter())
                .filter_map(|(key, steps)| Some((key.clone(), steps.clone()?)))
                .collect(),
            history,
            configuration_history: (document.household.as_ref())
                .and_then(|household| household.configuration_history)
                .unwrap_or(true),
        }),
        false => Err(problems),
    }
}

/// The modes of the document (D157): each with its name and the screens a station shows while it is active there, which
/// are the configuration's and are each named once.
fn mode_setups(document: &Document, problem: &mut impl FnMut(String, String)) -> Vec<Mode> {
    (document.modes.iter())
        .map(|(key, written)| {
            let mut seen = BTreeSet::new();
            for (index, screen) in written.screens.iter().enumerate() {
                let at = format!("modes.{key}.screens.{index}");
                if !document.screens.contains_key(screen) {
                    problem(at, format!("there is no screen '{screen}' in screens"));
                } else if !seen.insert(screen) {
                    problem(at, format!("the mode names the screen '{screen}' twice"));
                }
            }
            Mode {
                key: key.clone(),
                name: written.name.clone(),
                screens: written.screens.clone(),
            }
        })
        .collect()
}

/// The rules of the document, the household's and the modes', each with its scope, condition and restrictions read
/// (ADR 0009, D95 to D98), in the order of their keys. One with a problem is left out. A mode's rule binds only where
/// the mode is active, has a key no other rule has, and keeps no counter: it reads the household's, which a mode does
/// not reset (D157).
fn rule_setups(
    document: &Document,
    items: &mut BTreeMap<ItemId, ItemAtSource>,
    scenes: &Scenes,
    problem: &mut impl FnMut(String, String),
) -> Rules {
    let mut rules = Vec::new();
    // The names of the counters, which a condition of any rule may read; a name used twice is wrong where it is used
    // again, in the order of the rules' keys.
    let mut names = BTreeMap::new();
    for (key, written) in &document.rules {
        let counter = written.counter.as_ref();
        let time = counter.is_some_and(|counter| counter.counts_time == Some(true));
        if let Some(name) = counter.and_then(|counter| counter.name.parse::<Slug>().ok())
            && names.insert(name.clone(), time).is_some()
        {
            problem(
                format!("rules.{key}.counter.name"),
                format!("another rule keeps a counter named '{name}'; a counter's name is unique"),
            );
        }
    }
    let household = (document.rules.iter()).map(|(key, written)| (None, key, written));
    let of_modes = (document.modes.iter()).flat_map(|(mode, written)| {
        (written.rules.iter()).map(move |(key, written)| (Some(mode), key, written))
    });
    let mut taken: BTreeSet<&ConfigKey> = document.rules.keys().collect();
    for (mode, key, written) in household.chain(of_modes) {
        let at = match mode {
            None => format!("rules.{key}"),
            Some(mode) => format!("modes.{mode}.rules.{key}"),
        };
        let mut fine = true;
        let mut wrong = |path: String, message: String| {
            fine = false;
            problem(path, message);
        };
        if mode.is_some() && !taken.insert(key) {
            wrong(
                at.clone(),
                format!(
                    "another rule has the key '{key}'; a rule's key is unique among the household's and the modes'"
                ),
            );
        }
        if mode.is_some() && written.counter.is_some() {
            wrong(
                format!("{at}.counter"),
                "a mode's rule keeps no counter: it reads the household's, which a mode does not reset".into(),
            );
        }
        let scope = rule_scope(document, &format!("{at}.scope"), &written.scope, &mut wrong);
        let condition = (written.condition.as_ref()).map(|condition| {
            rule_condition(
                &format!("{at}.if"),
                condition,
                0,
                &names,
                &document.modes,
                &mut wrong,
            )
        });
        let counter = match mode {
            None => rule_counter(document, &at, written, &mut wrong),
            Some(_) => None,
        };
        let trigger = (written.when.as_ref())
            .and_then(|when| rule_trigger(document, &format!("{at}.when"), when, &mut wrong));
        let timed = matches!(trigger, Some(Trigger::Time { .. }));
        if written.then.is_empty() {
            wrong(
                format!("{at}.then"),
                "a rule sets at least one restriction, or with `when` does at least one action"
                    .into(),
            );
        }
        let mut restrictions = Vec::new();
        let mut actions = Vec::new();
        for (index, effect) in written.then.iter().enumerate() {
            let at = format!("{at}.then.{index}");
            match (&effect.restrict, &effect.action, &written.when) {
                (Some(restrict), None, None) => {
                    if effect.with.is_some() {
                        wrong(format!("{at}.with"), "a restriction takes no `with`".into());
                    }
                    let feedback = effect.feedback.as_ref();
                    if let Some(restriction) = restriction(document, &at, restrict, feedback, &mut wrong) {
                        restrictions.push(restriction);
                    }
                }
                (None, Some(name), Some(_)) => {
                    if effect.feedback.is_some() {
                        wrong(
                            format!("{at}.feedback"),
                            "feedback is shown when a restriction bites; an action has none".into(),
                        );
                    }
                    let with = effect.with.as_ref();
                    if let Some(action) = rule_action(document, items, &at, name, with, scenes, &mut wrong) {
                        actions.push(action);
                    }
                }
                (Some(_), None, Some(_)) => wrong(
                    format!("{at}.restrict"),
                    "a rule with `when` does actions (`do`) when it fires; restrictions belong to a rule without it"
                        .into(),
                ),
                (None, Some(_), None) => wrong(
                    format!("{at}.do"),
                    "an action (`do`) is done when a trigger fires; the rule has no `when`".into(),
                ),
                _ => wrong(
                    at,
                    "an effect is exactly one of `restrict` and `do`".into(),
                ),
            }
        }
        let fire_when_uncertain = match written.when_uncertain.as_deref() {
            None | Some("skip") => false,
            Some("fire") => true,
            Some(other) => {
                wrong(
                    format!("{at}.when-uncertain"),
                    format!("`when-uncertain` is `fire` or `skip`; found '{other}'"),
                );
                false
            }
        };
        let catch_up_ms = match written.catch_up.as_deref() {
            None => 0,
            Some(written) => match seconds(written).and_then(|seconds| seconds.checked_mul(1000)) {
                Some(ms) => ms,
                None => {
                    wrong(
                        format!("{at}.catch-up"),
                        format!("a time is written as `90s`, `30m` or `2h`; found '{written}'"),
                    );
                    0
                }
            },
        };
        for (field, given) in [
            ("when-uncertain", written.when_uncertain.is_some()),
            ("catch-up", written.catch_up.is_some()),
        ] {
            // A trigger that is wrong says so itself.
            if given && trigger.is_some() && !timed {
                wrong(
                    format!("{at}.{field}"),
                    format!(
                        "`{field}` is for a trigger of the time of day (`when: {{ time: … }}`)"
                    ),
                );
            } else if given && written.when.is_none() {
                wrong(
                    format!("{at}.{field}"),
                    format!(
                        "`{field}` is for a rule with a trigger of the time of day; it is not built for conditions"
                    ),
                );
            }
        }
        if let (true, Some(scope)) = (fine, scope) {
            rules.push(RuleSetup {
                key: key.clone(),
                scope,
                condition,
                restrictions,
                counter,
                trigger,
                actions,
                fire_when_uncertain,
                catch_up_ms,
                mode: mode.cloned(),
            });
        }
    }
    rules.sort_by(|one, other| one.key.cmp(&other.key));
    Rules::new(rules)
}

/// The deepest a condition nests: `all`, `any` and `not` within one another.
const CONDITION_DEPTH: usize = 8;

/// The longest grace period, in seconds: an hour.
const LONGEST_GRACE_S: u32 = 3600;

/// The counter a rule keeps, and its grace period; nothing when it keeps none, or when it is wrong, which is said.
fn rule_counter(
    document: &Document,
    at: &str,
    written: &RuleDocument,
    problem: &mut impl FnMut(String, String),
) -> Option<Counter> {
    let grace_ms = match &written.grace {
        None => Some(0),
        // As `180s`, `500ms` or `3m`, the forms a template's duration takes (D131).
        Some(grace) => match (millis(grace).or_else(|| seconds(grace)?.checked_mul(1000)))
            .filter(|ms| *ms <= LONGEST_GRACE_S * 1000)
        {
            Some(ms) => Some(u64::from(ms)),
            None => {
                problem(
                    format!("{at}.grace"),
                    format!(
                        "a grace period is a whole number of milliseconds, seconds or minutes, as 180s, \
                         up to {LONGEST_GRACE_S}s; found '{grace}'"
                    ),
                );
                None
            }
        },
    };
    let Some(counter) = &written.counter else {
        if written.grace.is_some() {
            problem(
                format!("{at}.grace"),
                "a grace period is how long an item is heard before it counts; this rule keeps no counter".into(),
            );
        }
        return None;
    };
    let at = format!("{at}.counter");
    let name = match counter.name.parse::<Slug>() {
        Ok(name) => Some(name),
        Err(_) => {
            problem(
                format!("{at}.name"),
                format!(
                    "a counter's name is lowercase letters, digits and dashes; found '{}'",
                    counter.name
                ),
            );
            None
        }
    };
    if counter.window != "day" {
        problem(
            format!("{at}.window"),
            format!(
                "a counter counts by the household date: its window is 'day'; found '{}'",
                counter.window
            ),
        );
        return None;
    }
    let time = counter.counts_time == Some(true);
    // A counter of time counts every moment heard: there is no mistake to forgive (D132).
    if time && written.grace.is_some() {
        problem(
            format!("{at}.counts-time"),
            "a counter of time counts every moment an item is heard; it takes no grace period"
                .into(),
        );
        return None;
    }
    let counts = counter.counts.as_ref();
    let filter = item_filter(
        document,
        &format!("{at}.counts"),
        counts.and_then(|counts| counts.items.as_deref()),
        counts.and_then(|counts| counts.types.as_deref()),
        problem,
    );
    Some(Counter {
        name: name?,
        filter,
        automatic: counts
            .and_then(|counts| counts.automatic_starts)
            .unwrap_or(true),
        grace_ms: grace_ms?,
        time,
    })
}

/// The item filter of D95 at `at`: the items named, with what the node lists through them, and the types named.
fn item_filter(
    document: &Document,
    at: &str,
    items: Option<&[ItemReference]>,
    types: Option<&[String]>,
    problem: &mut impl FnMut(String, String),
) -> ItemFilter {
    let mut filter = ItemFilter::default();
    for (index, reference) in items.into_iter().flatten().enumerate() {
        let at = format!("{at}.items.{index}");
        filter
            .items
            .extend(reference_id(document, &at, reference, problem));
    }
    for (index, written) in types.into_iter().flatten().enumerate() {
        match written.parse::<ItemType>() {
            Ok(kind) => {
                filter.types.insert(kind);
            }
            Err(()) => {
                let names: Vec<&str> = ItemType::ALL.iter().map(|kind| kind.as_str()).collect();
                let names = names.join(", ");
                problem(
                    format!("{at}.types.{index}"),
                    format!("there is no item type '{written}'; the types are {names}"),
                );
            }
        }
    }
    filter
}

fn rule_scope(
    document: &Document,
    at: &str,
    written: &ScopeDocument,
    problem: &mut impl FnMut(String, String),
) -> Option<Scope> {
    match written {
        ScopeDocument::Word(word) if word == "household" => Some(Scope::Household),
        ScopeDocument::Word(word) => {
            problem(
                at.into(),
                format!(
                    "a scope is 'household', or names a profile, a station or an output; found '{word}'"
                ),
            );
            None
        }
        ScopeDocument::Named(named) => match (&named.profile, &named.station, &named.output) {
            (Some(profile), None, None) if document.profiles.contains_key(profile) => {
                Some(Scope::Profile(profile.clone()))
            }
            (Some(profile), None, None) => {
                problem(
                    format!("{at}.profile"),
                    format!("there is no profile '{profile}'"),
                );
                None
            }
            (None, Some(station), None) if document.stations.contains_key(station) => {
                Some(Scope::Station(station.clone()))
            }
            (None, Some(station), None) => {
                problem(
                    format!("{at}.station"),
                    format!("there is no station '{station}'"),
                );
                None
            }
            (None, None, Some(output)) => {
                let played = (document.stations.values()).any(|station| station.output == *output);
                match output.parse::<ConfigKey>() {
                    Ok(key) if played => Some(Scope::Output(key)),
                    _ => {
                        problem(
                            format!("{at}.output"),
                            format!(
                                "no station plays on '{output}'; an output is written as a station writes it, \
                                 '<output>/<device>'"
                            ),
                        );
                        None
                    }
                }
            }
            _ => {
                problem(
                    at.into(),
                    "a scope names exactly one of a profile, a station and an output".into(),
                );
                None
            }
        },
    }
}

/// A condition at `at`, `depth` levels into another; `Condition::All` of nothing stands in for one that is wrong, and
/// the problem is said.
fn rule_condition(
    at: &str,
    written: &ConditionDocument,
    depth: usize,
    counters: &BTreeMap<Slug, bool>,
    modes: &BTreeMap<ConfigKey, ModeDocument>,
    problem: &mut dyn FnMut(String, String),
) -> Condition {
    let wrong = Condition::All(Vec::new());
    if depth >= CONDITION_DEPTH {
        problem(
            at.into(),
            format!("conditions nest at most {CONDITION_DEPTH} deep"),
        );
        return wrong;
    }
    let ConditionDocument {
        all,
        any,
        not,
        time_between,
        counter,
        at_least,
        at_least_minutes,
        mode,
    } = written;
    let given = [
        all.is_some(),
        any.is_some(),
        not.is_some(),
        time_between.is_some(),
        counter.is_some(),
        mode.is_some(),
    ];
    if given.iter().filter(|given| **given).count() != 1 {
        problem(
            at.into(),
            "a condition is exactly one of all, any, not, time-between, counter and mode".into(),
        );
        return wrong;
    }
    if (at_least.is_some() || at_least_minutes.is_some()) && counter.is_none() {
        let field = match at_least.is_some() {
            true => "at-least",
            false => "at-least-minutes",
        };
        problem(
            format!("{at}.{field}"),
            format!("{field} says how much of a counter; this condition names no counter"),
        );
        return wrong;
    }
    if let Some(mode) = mode {
        if !modes.contains_key(mode) {
            problem(
                format!("{at}.mode"),
                format!("there is no mode '{mode}' in modes"),
            );
            return wrong;
        }
        return Condition::Mode(mode.clone());
    }
    if let Some(counter) = counter {
        let name = counter.parse::<Slug>().ok();
        let Some((counter, time)) =
            name.and_then(|name| Some((name.clone(), *counters.get(&name)?)))
        else {
            problem(
                format!("{at}.counter"),
                format!("no rule keeps a counter named '{counter}'"),
            );
            return wrong;
        };
        // A counter of time is read in minutes, one of items in items (D132): a count is of one or the other.
        let (field, wanted, other) = match time {
            true => ("at-least-minutes", at_least_minutes, at_least),
            false => ("at-least", at_least, at_least_minutes),
        };
        if other.is_some() {
            let (what, other_field) = match time {
                true => ("minutes heard", "at-least"),
                false => ("items", "at-least-minutes"),
            };
            problem(
                format!("{at}.{other_field}"),
                format!(
                    "the counter '{counter}' counts {what}: the condition reads it with {field}"
                ),
            );
            return wrong;
        }
        return match wanted.map(u32::try_from) {
            Some(Ok(at_least)) => Condition::CounterAtLeast { counter, at_least },
            Some(_) => {
                problem(
                    format!("{at}.{field}"),
                    format!(
                        "{field} is a whole number from 0, which always holds; found {}",
                        wanted.unwrap_or_default()
                    ),
                );
                wrong
            }
            None => {
                problem(
                    at.into(),
                    format!(
                        "a condition on a counter says how many {} it needs: {field}",
                        if time { "minutes" } else { "items" }
                    ),
                );
                wrong
            }
        };
    }
    let list =
        |field: &str, conditions: &[ConditionDocument], problem: &mut dyn FnMut(String, String)| {
            (conditions.iter().enumerate())
                .map(|(index, condition)| {
                    let at = format!("{at}.{field}.{index}");
                    rule_condition(&at, condition, depth + 1, counters, modes, problem)
                })
                .collect()
        };
    if let Some(all) = all {
        return Condition::All(list("all", all, problem));
    }
    if let Some(any) = any {
        return Condition::Any(list("any", any, problem));
    }
    if let Some(not) = not {
        let inner = rule_condition(
            &format!("{at}.not"),
            not,
            depth + 1,
            counters,
            modes,
            problem,
        );
        return Condition::Not(Box::new(inner));
    }
    let at = format!("{at}.time-between");
    let window = time_between.as_deref().unwrap_or_default();
    let minutes: Vec<Option<u16>> = window.iter().map(|written| minute(written)).collect();
    match minutes[..] {
        [Some(from), Some(to)] if from != to => Condition::TimeBetween { from, to },
        [Some(_), Some(_)] => {
            problem(
                at,
                "a window of time ends at another time than it starts".into(),
            );
            wrong
        }
        [_, _] => {
            problem(
                at,
                "a time of day is written as HH:MM, from 00:00 to 23:59".into(),
            );
            wrong
        }
        _ => {
            problem(
                at,
                "a window of time is two times of day, its start and its end".into(),
            );
            wrong
        }
    }
}

/// The pattern of a time of day as [`minute`] reads it, for the configuration's JSON Schema.
pub const TIME_OF_DAY_PATTERN: &str = "^([01][0-9]|2[0-3]):[0-5][0-9]$";

/// A time of day written `HH:MM`, in minutes after midnight.
fn minute(written: &str) -> Option<u16> {
    let (hours, minutes) = written.split_once(':')?;
    let digits = |part: &str| {
        (part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<u16>().ok())
            .flatten()
    };
    let (hours, minutes) = (digits(hours)?, digits(minutes)?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// A rule's trigger written at `at`, or none and a problem (D100).
fn rule_trigger(
    document: &Document,
    at: &str,
    written: &TriggerDocument,
    problem: &mut impl FnMut(String, String),
) -> Option<Trigger> {
    let TriggerDocument {
        time,
        days,
        inactivity,
        playback,
        items,
        types,
        press,
        profile,
        to,
        timer,
        webhook,
    } = written;
    let given = [
        time.is_some(),
        inactivity.is_some(),
        playback.is_some(),
        press.is_some(),
        profile.is_some(),
        timer.is_some(),
        webhook.is_some(),
    ];
    if given.iter().filter(|given| **given).count() != 1 {
        problem(
            at.into(),
            "a trigger is exactly one of time, inactivity, playback, press, profile, timer and webhook"
                .into(),
        );
        return None;
    }
    let mut fine = true;
    for (field, given, with) in [
        ("days", days.is_some(), time.is_some().then_some("time")),
        (
            "items",
            items.is_some(),
            playback.is_some().then_some("playback"),
        ),
        (
            "types",
            types.is_some(),
            playback.is_some().then_some("playback"),
        ),
        ("to", to.is_some(), profile.is_some().then_some("profile")),
    ] {
        if given && with.is_none() {
            let owner = match field {
                "days" => "time",
                "to" => "profile",
                _ => "playback",
            };
            problem(
                format!("{at}.{field}"),
                format!("`{field}` goes with a trigger of `{owner}`"),
            );
            fine = false;
        }
    }
    if !fine {
        return None;
    }
    if let Some(time) = time {
        let Some(minute) = minute(time) else {
            problem(
                format!("{at}.time"),
                "a time of day is written as HH:MM, from 00:00 to 23:59".into(),
            );
            return None;
        };
        let mut every = Days::ALL;
        if let Some(days) = days {
            every = Days::NONE;
            for (index, day) in days.iter().enumerate() {
                match Days::WORDS.iter().position(|word| word == day) {
                    Some(position) => every = every.with(position),
                    None => {
                        problem(
                            format!("{at}.days.{index}"),
                            format!(
                                "a day is one of mon, tue, wed, thu, fri, sat and sun; found '{day}'"
                            ),
                        );
                        return None;
                    }
                }
            }
            if every.is_empty() {
                problem(
                    format!("{at}.days"),
                    "a schedule names at least one day".into(),
                );
                return None;
            }
        }
        return Some(Trigger::Time {
            minute,
            days: every,
        });
    }
    if let Some(inactivity) = inactivity {
        return match seconds(inactivity).filter(|seconds| *seconds > 0) {
            Some(seconds) if seconds.checked_mul(1000).is_some() => {
                Some(Trigger::Inactivity { ms: seconds * 1000 })
            }
            _ => {
                problem(
                    format!("{at}.inactivity"),
                    format!(
                        "a time is written as `90s`, `20m` or `2h`, and is not 0; found '{inactivity}'"
                    ),
                );
                None
            }
        };
    }
    if let Some(playback) = playback {
        let Some(event) = PlaybackEvent::ALL
            .into_iter()
            .find(|event| event.as_str() == playback)
        else {
            problem(
                format!("{at}.playback"),
                format!("a playback trigger is started, ended or stopped; found '{playback}'"),
            );
            return None;
        };
        let filter = item_filter(document, at, items.as_deref(), types.as_deref(), problem);
        return Some(Trigger::Playback { event, filter });
    }
    if let Some(press) = press {
        // A placement's key has no `/`, and a pack's screen has one after its namespace.
        let placed = (press.rsplit_once('/')).and_then(|(screen, placement)| {
            let screen: ConfigKey = screen.parse().ok()?;
            let placement: Slug = placement.parse().ok()?;
            (document.screens.get(&screen))
                .is_some_and(|written| written.placements.contains_key(&placement))
                .then_some((screen, placement))
        });
        return match placed {
            Some((screen, placement)) => Some(Trigger::Press { screen, placement }),
            None => {
                problem(
                    format!("{at}.press"),
                    format!(
                        "a press names a placement of a screen as `<screen>/<placement>`; there is no '{press}'"
                    ),
                );
                None
            }
        };
    }
    if let Some(profile) = profile {
        if profile != "switched" {
            problem(
                format!("{at}.profile"),
                format!("a profile trigger is `switched`; found '{profile}'"),
            );
            return None;
        }
        if let Some(to) = to
            && !document.profiles.contains_key(to)
        {
            problem(format!("{at}.to"), format!("there is no profile '{to}'"));
            return None;
        }
        return Some(Trigger::ProfileSwitched { to: to.clone() });
    }
    if let Some(webhook) = webhook {
        return match webhook.parse::<Slug>() {
            Ok(webhook) => Some(Trigger::Webhook(webhook)),
            Err(_) => {
                problem(
                    format!("{at}.webhook"),
                    format!("a webhook is named by one lower-case word; found '{webhook}'"),
                );
                None
            }
        };
    }
    let timer = timer.as_deref().unwrap_or_default();
    match timer.parse::<ConfigKey>() {
        Ok(timer) => Some(Trigger::Timer(timer)),
        Err(_) => {
            problem(
                format!("{at}.timer"),
                format!("{TIMER_NAME}; found '{timer}'"),
            );
            None
        }
    }
}

/// The actions a rule and a scene do (D101, D126), each with the fields its `with` needs and those it may have.
const RULE_ACTIONS: [(&str, &[&str], &[&str]); 11] = [
    ("volume.set", &["percent"], &[]),
    ("volume.step", &["by"], &[]),
    ("playback.stop", &[], &["after", "timer", "fade", "from"]),
    ("play", &["item"], &["profile"]),
    ("profile.switch", &["profile"], &[]),
    ("timer.start", &["timer", "after"], &[]),
    ("timer.cancel", &["timer"], &[]),
    ("http.request", &["request"], &[]),
    ("scene.run", &["scene"], &[]),
    ("mode.start", &["mode"], &["until", "for"]),
    ("mode.stop", &[], &["mode"]),
];

/// The timer that `playback.stop` with `after` starts unless it names one (D127).
const SLEEP: &str = "sleep";

/// How a timer is named: by a word of the household's, or of a pack's in the pack's namespace, as its keys are.
const TIMER_NAME: &str = "a timer is named by one lower-case word, or a pack's by its namespace and one, as `classic-tales/sleep`";

/// The shortest and the longest fade, in seconds (D133).
const FADE_SHORTEST_S: u32 = 5;
const FADE_LONGEST_S: u32 = 300;

/// The fade when a restriction's overrun names none, in seconds (D133).
const FADE_S: u32 = 30;

/// The longest overrun of a restriction, in seconds: an hour (D132).
const LONGEST_OVERRUN_S: u32 = 3600;

/// A fade written at `at`, in milliseconds, or none and a problem (D133).
fn fade(at: &str, written: &str, problem: &mut dyn FnMut(String, String)) -> Option<u32> {
    let fade_ms = seconds(written)
        .filter(|seconds| (FADE_SHORTEST_S..=FADE_LONGEST_S).contains(seconds))
        .map(|seconds| seconds * 1000);
    if fade_ms.is_none() {
        problem(
            at.into(),
            format!(
                "a fade is a time from {FADE_SHORTEST_S}s to {}m, as `30s`; found '{written}'",
                FADE_LONGEST_S / 60
            ),
        );
    }
    fade_ms
}

/// The scenes, by their keys, each with its steps and the steps of the scenes it runs in their places; none for one
/// that is wrong, which a problem says where the scene is written (D126, D128).
type Scenes = BTreeMap<ConfigKey, Option<Vec<RuleAction>>>;

/// The scenes as written, each checked once: its steps are the actions of a rule or `scene.run` of another scene,
/// which takes its place; a scene that runs itself through others is wrong, and so is one of more than [`MOST_STEPS`]
/// steps once the scenes it runs are in their places. `on-error` is refused (ADR 0035).
fn scenes(
    document: &Document,
    items: &mut BTreeMap<ItemId, ItemAtSource>,
    problem: &mut impl FnMut(String, String),
) -> Scenes {
    let mut done = Scenes::new();
    for key in document.scenes.keys() {
        scene(document, items, key, &mut Vec::new(), &mut done, problem);
    }
    done
}

/// The steps of the scene `key`, with the scenes it runs in their places, or none if it is wrong; `path` holds the
/// scenes that run it, so that a cycle is found and said with its path.
fn scene(
    document: &Document,
    items: &mut BTreeMap<ItemId, ItemAtSource>,
    key: &ConfigKey,
    path: &mut Vec<ConfigKey>,
    done: &mut Scenes,
    problem: &mut impl FnMut(String, String),
) -> Option<Vec<RuleAction>> {
    if let Some(steps) = done.get(key) {
        return steps.clone();
    }
    let written = document.scenes.get(key)?;
    path.push(key.clone());
    let mut steps = Vec::new();
    let mut wrong = false;
    let empty = Scenes::new();
    for (index, step) in written.steps.iter().enumerate() {
        let at = format!("scenes.{key}.steps[{index}]");
        if step.on_error.is_some() {
            problem(
                format!("{at}.on-error"),
                "`on-error` is not read: a step does not wait for what fails later, and one that fails stops nothing (ADR 0035)".into(),
            );
            wrong = true;
            continue;
        }
        if step.action != "scene.run" {
            let with = step.with.as_ref();
            match rule_action(document, items, &at, &step.action, with, &empty, problem) {
                Some(action) => steps.push(action),
                None => wrong = true,
            }
            continue;
        }
        let Some(run) = scene_named(document, &at, step.with.as_ref(), problem) else {
            wrong = true;
            continue;
        };
        if let Some(from) = path.iter().position(|scene| *scene == run) {
            let cycle: Vec<String> = (path[from..].iter())
                .chain([&run])
                .map(ToString::to_string)
                .collect();
            problem(
                format!("{at}.with.scene"),
                format!("a scene may not run itself: {}", cycle.join(" → ")),
            );
            wrong = true;
            continue;
        }
        match self::scene(document, items, &run, path, done, problem) {
            Some(run) => steps.extend(run),
            None => wrong = true,
        }
    }
    path.pop();
    if !wrong && (steps.is_empty() || steps.len() > MOST_STEPS) {
        problem(
            format!("scenes.{key}.steps"),
            format!(
                "a scene has from 1 to {MOST_STEPS} steps, with those of the scenes it runs; found {}",
                steps.len()
            ),
        );
        wrong = true;
    }
    let steps = (!wrong).then_some(steps);
    done.insert(key.clone(), steps.clone());
    steps
}

/// The scene that `scene.run` written at `at` runs, if its `with` names one the configuration has.
fn scene_named(
    document: &Document,
    at: &str,
    with: Option<&RuleWithDocument>,
    problem: &mut impl FnMut(String, String),
) -> Option<ConfigKey> {
    let with = with.filter(|with| {
        let RuleWithDocument {
            percent,
            by,
            item,
            profile,
            timer,
            after,
            request,
            scene: _,
            fade,
            from,
            mode,
            until,
            lasting,
        } = with;
        mode.is_none()
            && until.is_none()
            && lasting.is_none()
            && percent.is_none()
            && by.is_none()
            && item.is_none()
            && profile.is_none()
            && timer.is_none()
            && after.is_none()
            && request.is_none()
            && fade.is_none()
            && from.is_none()
    });
    let Some(scene) = with.and_then(|with| with.scene.clone()) else {
        problem(
            format!("{at}.with"),
            "`scene.run` takes the scene in `with`, as `with: { scene: good-night }`, and nothing else".into(),
        );
        return None;
    };
    if !document.scenes.contains_key(&scene) {
        problem(
            format!("{at}.with.scene"),
            format!("there is no scene '{scene}'"),
        );
        return None;
    }
    Some(scene)
}

/// A rule's action written at `at` with the name `name`, or none and a problem (D101). The item `play` plays is added
/// to `items`, so that the node describes it.
fn rule_action(
    document: &Document,
    items: &mut BTreeMap<ItemId, ItemAtSource>,
    at: &str,
    name: &str,
    with: Option<&RuleWithDocument>,
    scenes: &Scenes,
    problem: &mut impl FnMut(String, String),
) -> Option<RuleAction> {
    if name == "scene.run" {
        let scene = scene_named(document, at, with, problem)?;
        // A scene that is wrong was said where it is written.
        let steps = scenes.get(&scene).cloned().flatten()?;
        return Some(RuleAction::Scene { scene, steps });
    }
    let Some((name, needs, may)) = RULE_ACTIONS.into_iter().find(|(known, ..)| *known == name)
    else {
        let message = match ActionDocument::deserialize(serde::de::value::StrDeserializer::<
            serde::de::value::Error,
        >::new(name))
        {
            Ok(_) => format!(
                "a rule or a scene does not do '{name}': it needs someone at a station's keys; they do {}",
                RULE_ACTIONS.map(|(name, ..)| name).join(", ")
            ),
            Err(_) => format!(
                "there is no action '{name}'; a rule or a scene does {}",
                RULE_ACTIONS.map(|(name, ..)| name).join(", ")
            ),
        };
        problem(format!("{at}.do"), message);
        return None;
    };
    let empty = RuleWithDocument {
        percent: None,
        by: None,
        item: None,
        profile: None,
        timer: None,
        after: None,
        request: None,
        scene: None,
        fade: None,
        from: None,
        mode: None,
        until: None,
        lasting: None,
    };
    let with = with.unwrap_or(&empty);
    let given = [
        ("percent", with.percent.is_some()),
        ("by", with.by.is_some()),
        ("item", with.item.is_some()),
        ("profile", with.profile.is_some()),
        ("timer", with.timer.is_some()),
        ("after", with.after.is_some()),
        ("request", with.request.is_some()),
        ("scene", with.scene.is_some()),
        ("fade", with.fade.is_some()),
        ("from", with.from.is_some()),
        ("mode", with.mode.is_some()),
        ("until", with.until.is_some()),
        ("for", with.lasting.is_some()),
    ];
    let takes: Vec<&str> = needs.iter().chain(may).copied().collect();
    let mut fine = true;
    for (field, given) in given {
        if given && !takes.contains(&field) {
            problem(
                format!("{at}.with.{field}"),
                match &takes[..] {
                    [] => format!("`{name}` takes no `with`"),
                    _ => format!(
                        "`{name}` takes {} in `with`, not `{field}`",
                        takes.join(" and ")
                    ),
                },
            );
            fine = false;
        }
    }
    for field in needs {
        if !given
            .iter()
            .any(|(given, written)| given == field && *written)
        {
            problem(
                format!("{at}.with"),
                format!("`{name}` needs `{field}` in `with`"),
            );
            fine = false;
        }
    }
    if !fine {
        return None;
    }
    let after = |problem: &mut dyn FnMut(String, String)| {
        let written = with.after.as_deref().unwrap_or_default();
        let after_ms = seconds(written)
            .filter(|seconds| *seconds > 0)
            .and_then(|seconds| seconds.checked_mul(1000));
        if after_ms.is_none() {
            problem(
                format!("{at}.with.after"),
                format!(
                    "a time is written as `90s`, `20m` or `2h`, and is not 0; found '{written}'"
                ),
            );
        }
        after_ms
    };
    let timer = |problem: &mut dyn FnMut(String, String)| {
        let written = with.timer.as_deref().unwrap_or_default();
        let parsed = written.parse::<ConfigKey>().ok();
        if parsed.is_none() {
            problem(
                format!("{at}.with.timer"),
                format!("{TIMER_NAME}; found '{written}'"),
            );
        }
        parsed
    };
    match name {
        "volume.set" => {
            let percent = with.percent.unwrap_or_default();
            match u8::try_from(percent)
                .ok()
                .filter(|percent| *percent <= LOUDEST)
            {
                Some(percent) => Some(RuleAction::VolumeSet(percent)),
                None => {
                    problem(
                        format!("{at}.with.percent"),
                        format!("a volume is from 0 to {LOUDEST} per cent; found {percent}"),
                    );
                    None
                }
            }
        }
        "volume.step" => {
            let by = with.by.unwrap_or_default();
            match by != 0 && (-VOLUME_STEP..=VOLUME_STEP).contains(&by) {
                true => Some(RuleAction::VolumeStep(by as i8)),
                false => {
                    problem(
                        format!("{at}.with.by"),
                        format!(
                            "a volume step is from -{VOLUME_STEP} to {VOLUME_STEP} points, and not 0; found {by}"
                        ),
                    );
                    None
                }
            }
        }
        // With `after`, a timer of the station that stops what plays when it runs out: `sleep` unless named (D127);
        // with `fade`, what plays fades out first (D133); with `from: last-press`, a press starts the timer again (D134).
        "playback.stop" => {
            let fade_ms = match &with.fade {
                None => Some(0),
                Some(written) => fade(&format!("{at}.with.fade"), written, problem),
            };
            let from_press = match with.from.as_deref() {
                None => Some(false),
                Some(_) if with.after.is_none() => {
                    problem(
                        format!("{at}.with.from"),
                        "`from` says where the time of `after` counts from; give `after`".into(),
                    );
                    None
                }
                Some("start") => Some(false),
                Some("last-press") => Some(true),
                Some(other) => {
                    problem(
                        format!("{at}.with.from"),
                        format!("`from` is `start` or `last-press`; found '{other}'"),
                    );
                    None
                }
            };
            let after = match (&with.after, &with.timer) {
                (None, None) => Some(None),
                (None, Some(_)) => {
                    problem(
                        format!("{at}.with.timer"),
                        "`playback.stop` takes a timer with `after`, the time after which it stops"
                            .into(),
                    );
                    None
                }
                (Some(_), named) => {
                    let timer = match named {
                        Some(_) => timer(problem),
                        None => Some(SLEEP.parse().expect("`sleep` is a timer's name")),
                    };
                    let after_ms = after(problem);
                    Some(Some((timer?, after_ms?)))
                }
            };
            let (after, fade_ms, from_press) = (after?, fade_ms?, from_press?);
            Some(RuleAction::Command(Command::Stop {
                after,
                fade_ms,
                from_press,
            }))
        }
        // With `profile`, what plays belongs to that profile rather than to the rule's (F-SES-9). A private profile is
        // not named: a rule plays for one only while it is active on the station, as the profile the rule is written
        // for or as the active one, and a name would make the rule act as it elsewhere, which is a grant of a user's
        // that a rule has no way to hold (ADR 0013). The household's own profile, which `household.profile` may name
        // and make private, is named as `household` says it: what a rule plays for it is masked where it is private.
        "play" => {
            let household =
                (document.household.as_ref()).and_then(|household| household.profile.as_ref());
            // `active` and `household` are words for the station's active profile and the household's profile, not
            // keys: a profile keyed `active` is not named here (ADR 0043).
            let profile = match &with.profile {
                None => Some(None),
                Some(word) if word.to_string() == "active" => Some(Some(PlayFor::Active)),
                Some(word) if word.to_string() == "household" => Some(Some(PlayFor::Household)),
                Some(profile) => match document.profiles.get(profile) {
                    None => {
                        problem(
                            format!("{at}.with.profile"),
                            format!("there is no profile '{profile}'"),
                        );
                        None
                    }
                    Some(written)
                        if written.visibility == Visibility::Private
                            && household != Some(profile) =>
                    {
                        problem(
                            format!("{at}.with.profile"),
                            format!(
                                "the profile '{profile}' is private: a rule plays for it only while it is active \
                                 on the station, as the profile the rule is written for or with `profile: active`"
                            ),
                        );
                        None
                    }
                    Some(_) => Some(Some(PlayFor::Profile(profile.clone()))),
                },
            };
            let item_at = format!("{at}.with.item");
            let item = match with.item.as_ref()? {
                ItemReference::Identifier(id) => Some(*id),
                ItemReference::AtSource(reference) => {
                    at_source(document, &item_at, reference, problem).map(|item| {
                        let id = item.id;
                        items.entry(id).or_insert(item);
                        id
                    })
                }
            };
            Some(RuleAction::Play {
                item: item?,
                profile: profile?,
            })
        }
        "profile.switch" => {
            let profile = with.profile.clone()?;
            let refused = match document.profiles.get(&profile) {
                None => Some(format!("there is no profile '{profile}'")),
                Some(written) if written.visibility == Visibility::Private => {
                    Some(private_switch(&profile))
                }
                Some(_) => None,
            };
            if let Some(refused) = refused {
                problem(format!("{at}.with.profile"), refused);
                return None;
            }
            Some(RuleAction::SwitchProfile(profile))
        }
        "timer.start" => {
            let timer = timer(problem);
            let after_ms = after(problem);
            let (timer, after_ms) = (timer?, after_ms?);
            Some(RuleAction::Command(Command::StartTimer { timer, after_ms }))
        }
        "http.request" => {
            let request = with.request.clone()?;
            if !document.http_requests.contains_key(&request) {
                problem(
                    format!("{at}.with.request"),
                    format!("there is no request '{request}' in http-requests"),
                );
                return None;
            }
            Some(RuleAction::Command(Command::Request(request)))
        }
        "mode.start" | "mode.stop" => {
            let mode = with.mode.clone();
            if let Some(mode) = &mode
                && !document.modes.contains_key(mode)
            {
                problem(
                    format!("{at}.with.mode"),
                    format!("there is no mode '{mode}' in modes"),
                );
                return None;
            }
            if name == "mode.stop" {
                return Some(RuleAction::StopMode(mode));
            }
            let end = match mode_end(with.until.as_deref(), with.lasting.as_deref()) {
                Ok(end) => end,
                Err((field, message)) => {
                    problem(format!("{at}.with{field}"), message);
                    return None;
                }
            };
            Some(RuleAction::StartMode { mode: mode?, end })
        }
        _ => timer(problem).map(|timer| RuleAction::Command(Command::CancelTimer(timer))),
    }
}

/// When a mode that `mode.start` or the API starts ends by itself (D158): `until` a time of day, as `HH:MM`, after
/// the time `lasting` gives, as `2h`, or never for neither. Otherwise what is wrong: the field, as `.until` or `.for`, or
/// nothing for both, and why.
pub fn mode_end(
    until: Option<&str>,
    lasting: Option<&str>,
) -> Result<ModeEnd, (&'static str, String)> {
    match (until, lasting) {
        (None, None) => Ok(ModeEnd::Never),
        (Some(until), None) => minute(until).map(ModeEnd::At).ok_or_else(|| {
            let message = format!("a time of day is written as `HH:MM`; found '{until}'");
            (".until", message)
        }),
        (None, Some(lasting)) => (seconds(lasting).filter(|seconds| *seconds > 0))
            .map(|seconds| ModeEnd::After(u64::from(seconds) * 1000))
            .ok_or_else(|| {
                let message = format!(
                    "a time is written as `90s`, `20m` or `2h`, and is not 0; found '{lasting}'"
                );
                (".for", message)
            }),
        (Some(_), Some(_)) => Err((
            "",
            "a mode ends `until` a time of day or after a time (`for`), not both".into(),
        )),
    }
}

/// The node of a tree that `written` names at `at`, as a placement's `explore` writes it: `<source>` or
/// `<source>/<node key>` of a source's tree, or of a tree of the configuration, whose node is checked here, as a
/// source's tree cannot be (D115). A tree of a pack has the pack's namespace in its key, so it is written
/// `<namespace>/<tree>` or `<namespace>/<tree>/<node key>`: where the first word names neither a source nor a tree,
/// the first two name the tree.
fn node_reference(
    document: &Document,
    at: &str,
    written: &str,
    problem: &mut impl FnMut(String, String),
) -> Option<NodeAt> {
    let in_pack = |node: &NodeAt| {
        let (tree, rest) = match node.node.as_deref()?.split_once('/') {
            Some((tree, rest)) => (tree, Some(rest)),
            None => (node.node.as_deref()?, None),
        };
        let tree = format!("{}/{tree}", node.source)
            .parse::<ConfigKey>()
            .ok()?;
        document.trees.contains_key(&tree).then(|| NodeAt {
            source: tree,
            node: rest.map(Into::into),
        })
    };
    let parsed = written.parse::<NodeAt>().map(|node| {
        let named = document.sources.contains_key(&node.source)
            || document.trees.contains_key(&node.source);
        match named {
            true => node,
            false => in_pack(&node).unwrap_or(node),
        }
    });
    match parsed {
        Ok(node) if document.sources.contains_key(&node.source) => Some(node),
        Ok(node) => match (document.trees.get(&node.source), &node.node) {
            (Some(tree), Some(key)) if !tree.has(key) => {
                problem(
                    at.into(),
                    format!("the tree '{}' has no node '{key}'", node.source),
                );
                None
            }
            (Some(_), _) => Some(node),
            (None, _) => {
                problem(at.into(), no_source_or_tree(&node.source));
                None
            }
        },
        Err(error) => {
            problem(
                at.into(),
                format!("'{written}' is not `<source>` or `<source>/<node key>`: {error}"),
            );
            None
        }
    }
}

/// The nodes `explore: deny` selects (D123), as `nodes` and `except` at `at` write them.
fn node_filter(
    document: &Document,
    at: &str,
    restrict: &RestrictDocument,
    problem: &mut impl FnMut(String, String),
) -> NodeFilter {
    // An empty list would read as denying nothing, but a filter without `nodes` denies every node.
    if restrict.nodes.as_ref().is_some_and(Vec::is_empty) {
        problem(
            format!("{at}.nodes"),
            "nodes names at least one node; without it explore denies every node".into(),
        );
    }
    let mut nodes = |field: &str, written: Option<&[String]>| {
        let mut found: Vec<NodeAt> = Vec::new();
        for (index, written) in written.unwrap_or_default().iter().enumerate() {
            let at = format!("{at}.{field}.{index}");
            if let Some(node) = node_reference(document, &at, written, &mut *problem)
                && !found.contains(&node)
            {
                found.push(node);
            }
        }
        found
    };
    NodeFilter {
        nodes: nodes("nodes", restrict.nodes.as_deref()),
        except: nodes("except", restrict.except.as_deref()),
    }
}

fn restriction(
    document: &Document,
    at: &str,
    restrict: &RestrictDocument,
    feedback: Option<&FeedbackDocument>,
    problem: &mut impl FnMut(String, String),
) -> Option<Restriction> {
    let at_restrict = format!("{at}.restrict");
    let explore = restrict.explore.is_some();
    if !explore
        && restrict.unlock.is_none()
        && (restrict.nodes.is_some() || restrict.except.is_some())
    {
        problem(
            at_restrict.clone(),
            "nodes and except select what explore denies; play and volume.max take neither".into(),
        );
    }
    let limit = if let Some(written) = &restrict.unlock {
        if restrict.play.is_some() || restrict.volume_max.is_some() || explore {
            problem(
                at_restrict,
                "a restriction sets exactly one key: play, volume.max, explore or unlock".into(),
            );
            return None;
        }
        if restrict.items.is_some()
            || restrict.types.is_some()
            || restrict.nodes.is_some()
            || restrict.except.is_some()
        {
            problem(
                at_restrict.clone(),
                "unlock takes the keys of series, and neither items, types, nodes nor except"
                    .into(),
            );
        }
        if written.is_empty() {
            problem(
                format!("{at_restrict}.unlock"),
                "unlock names at least one series".into(),
            );
        }
        let mut series: Vec<ConfigKey> = Vec::new();
        for (index, key) in written.iter().enumerate() {
            if !document.series.contains_key(key) {
                problem(
                    format!("{at_restrict}.unlock.{index}"),
                    format!("there is no series '{key}'"),
                );
            } else if !series.contains(key) {
                series.push(key.clone());
            }
        }
        Limit::Unlock(series)
    } else {
        match (restrict.play, restrict.volume_max) {
            (None, None) if explore => {
                if restrict.items.is_some() || restrict.types.is_some() {
                    problem(
                        at_restrict.clone(),
                        "items and types select what play denies; explore takes nodes and except"
                            .into(),
                    );
                }
                Limit::ExploreDeny(node_filter(document, &at_restrict, restrict, problem))
            }
            (Some(PlayDocument::Deny), None) if !explore => Limit::PlayDeny(item_filter(
                document,
                &at_restrict,
                restrict.items.as_deref(),
                restrict.types.as_deref(),
                problem,
            )),
            (None, Some(percent)) if !explore => {
                if restrict.items.is_some() || restrict.types.is_some() {
                    problem(
                        at_restrict.clone(),
                        "items and types select what play denies; volume.max takes neither".into(),
                    );
                }
                match u8::try_from(percent)
                    .ok()
                    .filter(|percent| *percent <= LOUDEST)
                {
                    Some(percent) => Limit::VolumeMax(percent),
                    None => {
                        problem(
                            format!("{at_restrict}.volume.max"),
                            format!("a volume is from 0 to {LOUDEST} per cent; found {percent}"),
                        );
                        return None;
                    }
                }
            }
            _ => {
                problem(
                    at_restrict,
                    "a restriction sets exactly one key: play, volume.max, explore or unlock"
                        .into(),
                );
                return None;
            }
        }
    };
    let feedback = match feedback {
        None => Feedback::default_for(&limit),
        Some(feedback) => {
            let badge =
                (FeedbackBadge::ALL.into_iter()).find(|badge| badge.as_str() == feedback.badge);
            match badge {
                Some(badge) => Feedback {
                    badge,
                    say: words(
                        &format!("{at}.feedback.say"),
                        feedback.say.as_ref(),
                        problem,
                    ),
                },
                None => {
                    let found = &feedback.badge;
                    problem(
                        format!("{at}.feedback.badge"),
                        format!("a badge is limit, lock or max; found '{found}'"),
                    );
                    return None;
                }
            }
        }
    };
    // What plays when a `play: deny` starts to hold goes on for its overrun, then fades out and stops (D132).
    let stop = match (&restrict.overrun, &restrict.fade) {
        (None, None) => None,
        (None, Some(_)) => {
            problem(
                format!("{at_restrict}.fade"),
                "a fade says how what plays stops after the overrun; give `overrun`".into(),
            );
            return None;
        }
        (Some(_), _) if !matches!(limit, Limit::PlayDeny(_)) => {
            problem(
                format!("{at_restrict}.overrun"),
                "an overrun is how long what plays goes on once `play: deny` holds; this restriction sets no `play`"
                    .into(),
            );
            return None;
        }
        (Some(overrun), fade_written) => {
            let after_ms = seconds(overrun)
                .filter(|seconds| *seconds <= LONGEST_OVERRUN_S)
                .map(|seconds| seconds * 1000);
            if after_ms.is_none() {
                problem(
                    format!("{at_restrict}.overrun"),
                    format!(
                        "an overrun is a time up to {}h, as `5m`, or `0s` to stop at once; found '{overrun}'",
                        LONGEST_OVERRUN_S / 3600
                    ),
                );
            }
            let fade_ms = match fade_written {
                None => Some(FADE_S * 1000),
                Some(written) => fade(&format!("{at_restrict}.fade"), written, problem),
            };
            Some(Overrun {
                after_ms: after_ms?,
                fade_ms: fade_ms?,
            })
        }
    };
    // The word "max" says a volume goes no higher, which a node does not.
    if matches!(limit, Limit::ExploreDeny(_) | Limit::Unlock(_))
        && feedback.badge == FeedbackBadge::Max
    {
        let key = limit.key();
        problem(
            format!("{at}.feedback.badge"),
            format!("the badge of {key} is limit or lock"),
        );
        return None;
    }
    // A press at a ceiling is no refusal: the volume is as high as it may go, and the volume keys show "max".
    if matches!(limit, Limit::VolumeMax(_)) && !feedback.say.is_empty() {
        problem(
            format!("{at}.feedback.say"),
            "volume.max says nothing: a press at the ceiling is no refusal, and its keys show max"
                .into(),
        );
        return None;
    }
    Some(Restriction {
        limit,
        feedback,
        stop,
    })
}

/// The item a reference at `at` names: its identifier, or the one derived from where a source has it. Nothing, and a
/// problem, for a source the document does not have or a reference with neither or both of a path and a URI.
fn at_source(
    document: &Document,
    at: &str,
    reference: &SourceReference,
    problem: &mut impl FnMut(String, String),
) -> Option<ItemAtSource> {
    let source = document.sources.get(&reference.source);
    if source.is_none() {
        let name = &reference.source;
        problem(format!("{at}.source"), no_source(name));
    }
    let external = match (&reference.path, &reference.uri) {
        (Some(external), None) | (None, Some(external)) => Some(external),
        _ => {
            problem(
                at.into(),
                "an item at a source has either a path or a uri".into(),
            );
            None
        }
    };
    source.zip(external).map(|(source, external)| ItemAtSource {
        id: ItemId::derive(&source.plugin, external),
        source: reference.source.clone(),
        external: external.clone(),
    })
}

fn reference_id(
    document: &Document,
    at: &str,
    reference: &ItemReference,
    problem: &mut impl FnMut(String, String),
) -> Option<ItemId> {
    match reference {
        ItemReference::Identifier(id) => Some(*id),
        ItemReference::AtSource(reference) => {
            at_source(document, at, reference, problem).map(|item| item.id)
        }
    }
}

/// The trees of the document, each with its nodes read and checked (F-EXP-3, D115, D116). The items written by where
/// their sources have them join `items`, as those of placements do.
fn tree_setups(
    document: &Document,
    items: &mut BTreeMap<ItemId, ItemAtSource>,
    problem: &mut impl FnMut(String, String),
) -> Vec<TreeSetup> {
    let mut setups = Vec::new();
    for (key, written) in &document.trees {
        let at = format!("trees.{key}");
        if document.sources.contains_key(key) {
            problem(
                at.clone(),
                format!(
                    "'{key}' is a source too: a placement explores a tree or a source by its key, so they cannot \
                     share one"
                ),
            );
        }
        if written.roots.is_empty() {
            problem(format!("{at}.roots"), "a tree has at least one root".into());
        }
        let mut nodes = BTreeMap::new();
        let roots = (written.roots.iter().enumerate())
            .filter_map(|(index, node)| {
                let at = format!("{at}.roots.{index}");
                tree_node(document, node, &at, &mut nodes, items, problem)
            })
            .collect();
        setups.push(TreeSetup {
            key: key.clone(),
            roots,
            nodes,
        });
    }
    setups
}

/// Reads a node of a tree, and the nodes below it, into `nodes`; its key, unless it is wrong.
fn tree_node(
    document: &Document,
    written: &TreeNodeDocument,
    at: &str,
    nodes: &mut BTreeMap<String, Defined>,
    items: &mut BTreeMap<ItemId, ItemAtSource>,
    problem: &mut impl FnMut(String, String),
) -> Option<String> {
    let mut right = true;
    let mut wrong = |field: String, said: String| {
        problem(field, said);
        right = false;
    };
    if written.key.parse::<Slug>().is_err() {
        wrong(
            format!("{at}.key"),
            format!(
                "'{}' is not a key: lower-case letters, digits and hyphens",
                written.key
            ),
        );
    } else if nodes.contains_key(&written.key) {
        wrong(
            format!("{at}.key"),
            format!("the tree has the node '{}' already", written.key),
        );
    } else {
        // Taken before the nodes below it are read, so that none of them takes its key again.
        let taken = Defined {
            name: String::new(),
            children: Vec::new(),
            from: Vec::new(),
            items: Vec::new(),
            newest: false,
        };
        nodes.insert(written.key.clone(), taken);
    }
    if written.name.trim().is_empty() {
        wrong(format!("{at}.name"), "a node has a name".into());
    }
    if written.children.is_empty() && written.from.is_empty() && written.items.is_empty() {
        wrong(
            at.into(),
            "a node has children, items or nodes to list `from`".into(),
        );
    }
    let newest = match written.order.as_deref() {
        None | Some("listed") => false,
        Some("newest") => true,
        Some(other) => {
            wrong(
                format!("{at}.order"),
                format!("'{other}' is not an order: `listed` or `newest`"),
            );
            false
        }
    };
    let mut from = Vec::new();
    for (index, written) in written.from.iter().enumerate() {
        match written.parse::<NodeAt>() {
            Ok(node) if node.node.is_some() && document.sources.contains_key(&node.source) => {
                from.push(node);
            }
            Ok(node) if node.node.is_some() => {
                wrong(format!("{at}.from.{index}"), no_source(&node.source));
            }
            Ok(_) => wrong(
                format!("{at}.from.{index}"),
                format!("'{written}' names no node: `<source>/<node key>`"),
            ),
            Err(error) => wrong(
                format!("{at}.from.{index}"),
                format!("'{written}' is not `<source>/<node key>`: {error}"),
            ),
        }
    }
    let mut listed = Vec::new();
    for (index, reference) in written.items.iter().enumerate() {
        match reference {
            ItemReference::Identifier(id) => listed.push(*id),
            ItemReference::AtSource(reference) => {
                let found = at_source(
                    document,
                    &format!("{at}.items.{index}"),
                    reference,
                    &mut wrong,
                );
                if let Some(found) = found {
                    listed.push(found.id);
                    items.entry(found.id).or_insert(found);
                }
            }
        }
    }
    let children = (written.children.iter().enumerate())
        .filter_map(|(index, child)| {
            tree_node(
                document,
                child,
                &format!("{at}.children.{index}"),
                nodes,
                items,
                problem,
            )
        })
        .collect();
    if !right {
        return None;
    }
    nodes.insert(
        written.key.clone(),
        Defined {
            name: written.name.trim().into(),
            children,
            from,
            items: listed,
            newest,
        },
    );
    Some(written.key.clone())
}

/// The collections of the document, each with the items it lists or its rule read (F-COL-1, D75). The items written
/// at a source join `items`, which the host describes and whose containers it lists. One with a problem is left out.
fn collection_setups(
    document: &Document,
    items: &mut BTreeMap<ItemId, ItemAtSource>,
    problem: &mut impl FnMut(String, String),
) -> Vec<CollectionSetup> {
    let mut setups = Vec::new();
    for (key, written) in &document.collections {
        let at = format!("collections.{key}");
        let mut item = |field: &str,
                        reference: &ItemReference,
                        mut problem: &mut dyn FnMut(String, String)| {
            match reference {
                ItemReference::Identifier(id) => Some(*id),
                ItemReference::AtSource(reference) => {
                    let found =
                        at_source(document, &format!("{at}.{field}"), reference, &mut problem);
                    found.map(|found| {
                        let id = found.id;
                        items.entry(id).or_insert(found);
                        id
                    })
                }
            }
        };
        let rule = match (&written.listed, &written.smart) {
            (Some(listed), None) if listed.is_empty() => {
                problem(
                    format!("{at}.static"),
                    "a static collection lists at least one item".into(),
                );
                None
            }
            (Some(listed), None) => {
                let read: Vec<Option<ItemId>> = (listed.iter().enumerate())
                    .map(|(index, reference)| item(&format!("static.{index}"), reference, problem))
                    .collect();
                (read.iter().all(Option::is_some))
                    .then(|| Rule::Static(read.into_iter().flatten().collect()))
            }
            (None, Some(smart)) => {
                let rules = [
                    smart.latest_children_of.is_some(),
                    smart.random_of.is_some(),
                    smart.favourites_of.is_some(),
                ];
                let limit = match smart.limit {
                    None => Some(collection::LIMIT),
                    Some(limit) if (1..=collection::MOST).contains(&limit) => Some(limit),
                    Some(_) => {
                        problem(
                            format!("{at}.smart.limit"),
                            format!("a limit is from 1 to {}", collection::MOST),
                        );
                        None
                    }
                };
                match (
                    &smart.latest_children_of,
                    &smart.random_of,
                    &smart.favourites_of,
                ) {
                    _ if rules.into_iter().filter(|&rule| rule).count() != 1 => {
                        problem(
                            format!("{at}.smart"),
                            "a smart collection has one of latest-children-of, random-of and favourites-of".into(),
                        );
                        None
                    }
                    (Some(of), _, _) => {
                        let of = item("smart.latest-children-of", of, problem);
                        of.zip(limit).map(|(of, limit)| Rule::Latest { of, limit })
                    }
                    (_, Some(of), _) => {
                        let of = item("smart.random-of", of, problem);
                        of.zip(limit).map(|(of, limit)| Rule::Random { of, limit })
                    }
                    (_, _, Some(whose)) => {
                        if smart.limit.is_some() {
                            problem(
                                format!("{at}.smart.limit"),
                                "a collection of favourites lists them all, and takes no limit"
                                    .into(),
                            );
                        }
                        match whose {
                            _ if whose.namespace().is_none()
                                && whose.name().as_str() == ACTIVE_PROFILE =>
                            {
                                // A profile of that key could not be named here: the word would be taken for it.
                                if document.profiles.contains_key(whose) {
                                    problem(
                                        format!("{at}.smart.favourites-of"),
                                        format!(
                                            "`{ACTIVE_PROFILE}` is the active profile, so the profile \
                                             '{ACTIVE_PROFILE}' cannot be named here; give it another key"
                                        ),
                                    );
                                }
                                Some(Rule::Favourites(Whose::Active))
                            }
                            _ if document.profiles.contains_key(whose) => {
                                Some(Rule::Favourites(Whose::Profile(whose.clone())))
                            }
                            _ => {
                                problem(
                                    format!("{at}.smart.favourites-of"),
                                    format!(
                                        "there is no profile '{whose}'; `{ACTIVE_PROFILE}` is the active one"
                                    ),
                                );
                                None
                            }
                        }
                    }
                    _ => None,
                }
            }
            _ => {
                problem(at.clone(), "a collection is either static or smart".into());
                None
            }
        };
        let id = collection::id(key);
        if document.items.contains_key(&id) {
            problem(
                format!("items.{id}"),
                format!(
                    "the behaviours of the collection '{key}' are set in collections.{key}.behaviours"
                ),
            );
        }
        if let Some(rule) = rule {
            setups.push(CollectionSetup {
                key: key.clone(),
                name: written.name.clone(),
                rule,
            });
        }
    }
    setups
}

/// The word of `favourites-of` for the active profile of the station where a collection is pressed.
const ACTIVE_PROFILE: &str = "profile";

/// The series of the document, each with its recipe and corrections read (D61). One with a problem is left out.
fn series_setups(
    document: &Document,
    problem: &mut impl FnMut(String, String),
) -> Vec<SeriesSetup> {
    let mut setups = Vec::new();
    for (key, written) in &document.series {
        let at = format!("series.{key}");
        let from = at_source(
            document,
            &format!("{at}.recipe.from"),
            &written.recipe.from,
            problem,
        );
        let pattern = written.recipe.title_pattern.as_deref();
        let order = match (written.recipe.order, pattern) {
            (None | Some(OrderDocument::Source), None) => Some(Order::Source),
            (Some(OrderDocument::Number), None) => Some(Order::Number),
            (Some(OrderDocument::Released), None) => Some(Order::Released),
            (Some(OrderDocument::TitlePattern), Some(pattern)) => match Pattern::parse(pattern) {
                Ok(pattern) => Some(Order::TitlePattern(pattern)),
                Err(message) => {
                    problem(format!("{at}.recipe.title-pattern"), message);
                    None
                }
            },
            (Some(OrderDocument::TitlePattern), None) => {
                problem(
                    format!("{at}.recipe"),
                    "an order by title pattern needs a title-pattern".into(),
                );
                None
            }
            (_, Some(_)) => {
                problem(
                    format!("{at}.recipe.title-pattern"),
                    "a title-pattern is read only with order: title-pattern".into(),
                );
                None
            }
        };
        let mut corrections = Vec::new();
        for (index, correction) in written.corrections.iter().enumerate() {
            let at = format!("{at}.corrections.{index}");
            let mut id = |field: &str, reference: &ItemReference| {
                reference_id(document, &format!("{at}.{field}"), reference, problem)
            };
            let read = match correction {
                CorrectionDocument::Hide(HideDocument { hide }) => {
                    id("hide", hide).map(Correction::Hide)
                }
                CorrectionDocument::Rename(RenameDocument { rename, name }) => {
                    id("rename", rename).map(|item| Correction::Rename(item, name.clone()))
                }
                CorrectionDocument::Move(MoveDocument { moved, after }) => {
                    let item = id("move", moved);
                    match after {
                        None => item.map(|item| Correction::Move { item, after: None }),
                        Some(after) => {
                            let after = id("after", after);
                            item.zip(after).map(|(item, after)| Correction::Move {
                                item,
                                after: Some(after),
                            })
                        }
                    }
                }
            };
            corrections.extend(read);
        }
        if let (Some(from), Some(order)) = (from, order) {
            setups.push(SeriesSetup {
                key: key.clone(),
                name: written.name.clone(),
                from,
                order,
                corrections,
            });
        }
    }
    setups
}
